#!/usr/bin/env python3
"""Prepare, verify, and publish the fork's Windows-only GitHub releases."""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any


UPSTREAM_REPOSITORY = "crosswk/SayIt"
FORK_REPOSITORY = "jasmineamber/SayIt"
BASELINE_PATH = Path(".github/fork-release.json")
CHANNEL_BRANCH = "release-channel"
CHANNEL_FILE = "update.json"

UPSTREAM_TAG = re.compile(r"^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
OWN_TAG = re.compile(
    r"^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)-windows\.([1-9]\d*)$"
)
SHA512_BASE64 = re.compile(r"^[A-Za-z0-9+/]{86}==$")


class AutomationError(RuntimeError):
    pass


def version_tuple(version: str) -> tuple[int, int, int]:
    match = re.fullmatch(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", version)
    if not match:
        raise ValueError(f"invalid numeric version: {version}")
    return tuple(int(part) for part in match.groups())  # type: ignore[return-value]


def parse_upstream_tag(tag: str) -> tuple[int, int, int] | None:
    match = UPSTREAM_TAG.fullmatch(tag)
    return tuple(int(part) for part in match.groups()) if match else None  # type: ignore[return-value]


def parse_own_tag(tag: str) -> tuple[tuple[int, int, int], int] | None:
    match = OWN_TAG.fullmatch(tag)
    if not match:
        return None
    version = tuple(int(part) for part in match.groups()[:3])
    return version, int(match.group(4))  # type: ignore[return-value]


def expected_asset(version: str) -> str:
    return f"SayIt_{version}_x64-setup.exe"


def expected_own_tag(version: str, sequence: int) -> str:
    return f"v{version}-windows.{sequence}"


def validate_manifest(value: Any) -> dict[str, Any]:
    if not isinstance(value, dict) or value.get("schemaVersion") != 1:
        raise ValueError("unsupported update manifest schema")
    version = value.get("version")
    if not isinstance(version, str):
        raise ValueError("update manifest version is missing")
    version_tuple(version)
    tag = value.get("tag")
    parsed = parse_own_tag(tag) if isinstance(tag, str) else None
    if parsed is None or parsed[0] != version_tuple(version):
        raise ValueError("update manifest tag does not match its version")
    asset = value.get("asset")
    if asset != expected_asset(version):
        raise ValueError("update manifest asset does not match its version")
    checksum = value.get("sha512")
    if not isinstance(checksum, str) or not SHA512_BASE64.fullmatch(checksum):
        raise ValueError("update manifest SHA-512 is invalid")
    return value


def make_manifest(version: str, tag: str, installer: Path) -> dict[str, Any]:
    parsed = parse_own_tag(tag)
    if parsed is None or parsed[0] != version_tuple(version):
        raise ValueError("release tag does not match the application version")
    if installer.name != expected_asset(version):
        raise ValueError(
            f"unexpected installer name {installer.name!r}; expected {expected_asset(version)!r}"
        )
    digest = base64.b64encode(hashlib.sha512(installer.read_bytes()).digest()).decode("ascii")
    manifest = {
        "schemaVersion": 1,
        "version": version,
        "tag": tag,
        "asset": installer.name,
        "sha512": digest,
    }
    return validate_manifest(manifest)


def stable_upstream_releases(releases: list[dict[str, Any]]) -> list[dict[str, Any]]:
    stable = []
    for release in releases:
        tag = release.get("tag_name", "")
        version = parse_upstream_tag(tag)
        if (
            version is not None
            and not release.get("draft")
            and not release.get("prerelease")
            and release.get("published_at")
        ):
            stable.append(release)
    return sorted(
        stable,
        key=lambda release: (parse_upstream_tag(release["tag_name"]), release["id"]),
        reverse=True,
    )


def own_sequences(version: str, tags: list[str], releases: list[dict[str, Any]]) -> list[int]:
    wanted = version_tuple(version)
    names = list(tags)
    names.extend(str(release.get("tag_name", "")) for release in releases)
    sequences = []
    for name in names:
        parsed = parse_own_tag(name)
        if parsed is not None and parsed[0] == wanted:
            sequences.append(parsed[1])
    return sorted(set(sequences))


def published_for_version(version: str, releases: list[dict[str, Any]]) -> bool:
    wanted = version_tuple(version)
    return any(
        not release.get("draft")
        and not release.get("prerelease")
        and (parsed := parse_own_tag(str(release.get("tag_name", "")))) is not None
        and parsed[0] == wanted
        for release in releases
    )


def select_release(
    mode: str,
    requested_version: str | None,
    upstream: list[dict[str, Any]],
    own: list[dict[str, Any]],
    tags: list[str],
    baseline_id: int,
) -> dict[str, Any] | None:
    stable = stable_upstream_releases(upstream)
    if requested_version:
        version_tuple(requested_version)
        target = f"v{requested_version}"
        matches = [release for release in stable if release["tag_name"] == target]
        if not matches:
            raise AutomationError(f"upstream has no published stable release {target}")
        upstream_release = matches[0]
    else:
        candidates = [release for release in stable if int(release["id"]) > baseline_id]
        if mode == "normal":
            candidates = [
                release
                for release in candidates
                if not published_for_version(
                    ".".join(str(part) for part in parse_upstream_tag(release["tag_name"])),
                    own,
                )
            ]
        if not candidates:
            if mode == "normal":
                return None
            if not stable:
                raise AutomationError("upstream has no published stable release")
            candidates = stable
        upstream_release = candidates[0]

    version = ".".join(
        str(part) for part in parse_upstream_tag(upstream_release["tag_name"])  # type: ignore[union-attr]
    )
    sequences = own_sequences(version, tags, own)

    if mode == "rebuild":
        sequence = max(sequences, default=0) + 1
        existing_tag = None
    elif mode == "normal" and not published_for_version(version, own) and sequences:
        published_sequences = {
            parsed[1]
            for release in own
            if not release.get("draft")
            and not release.get("prerelease")
            and (parsed := parse_own_tag(str(release.get("tag_name", "")))) is not None
            and parsed[0] == version_tuple(version)
        }
        unpublished = [sequence for sequence in sequences if sequence not in published_sequences]
        sequence = max(unpublished) if unpublished else max(sequences) + 1
        existing_tag = expected_own_tag(version, sequence) if unpublished else None
    elif mode == "normal":
        sequence = 1
        existing_tag = None
    else:
        sequence = max(sequences, default=0) + 1
        existing_tag = None

    return {
        "version": version,
        "upstreamTag": upstream_release["tag_name"],
        "upstreamReleaseId": int(upstream_release["id"]),
        "ownTag": expected_own_tag(version, sequence),
        "existingTag": existing_tag,
        "sequence": sequence,
    }


def git(*args: str, check: bool = True, env: dict[str, str] | None = None) -> subprocess.CompletedProcess[str]:
    result = subprocess.run(
        ["git", *args],
        text=True,
        encoding="utf-8",
        errors="replace",
        capture_output=True,
        env=env,
    )
    if check and result.returncode != 0:
        raise AutomationError(
            f"git {' '.join(args)} failed ({result.returncode}): {result.stderr.strip()}"
        )
    return result


def git_output(*args: str) -> str:
    return git(*args).stdout.strip()


def api_request(method: str, path: str, payload: dict[str, Any] | None = None) -> Any:
    token = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN")
    if not token:
        raise AutomationError("GH_TOKEN or GITHUB_TOKEN is required")
    base = os.environ.get("GITHUB_API_URL", "https://api.github.com").rstrip("/")
    data = json.dumps(payload).encode("utf-8") if payload is not None else None
    request = urllib.request.Request(
        f"{base}{path}",
        data=data,
        method=method,
        headers={
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {token}",
            "User-Agent": "SayIt-fork-release",
            "X-GitHub-Api-Version": "2022-11-28",
            "Content-Type": "application/json",
        },
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        detail = error.read().decode("utf-8", errors="replace")
        raise AutomationError(f"GitHub API {method} {path} failed: {error.code} {detail}") from error


def api_list(path: str) -> list[dict[str, Any]]:
    separator = "&" if "?" in path else "?"
    page = 1
    items: list[dict[str, Any]] = []
    while True:
        batch = api_request("GET", f"{path}{separator}per_page=100&page={page}")
        if not isinstance(batch, list):
            raise AutomationError(f"GitHub API {path} did not return a list")
        items.extend(batch)
        if len(batch) < 100:
            return items
        page += 1


def run_url() -> str:
    server = os.environ.get("GITHUB_SERVER_URL", "https://github.com")
    repository = os.environ.get("GITHUB_REPOSITORY", FORK_REPOSITORY)
    run_id = os.environ.get("GITHUB_RUN_ID", "")
    return f"{server}/{repository}/actions/runs/{run_id}" if run_id else "(manual run)"


def report_issue(title: str, body: str) -> None:
    try:
        issues = api_list(f"/repos/{FORK_REPOSITORY}/issues?state=open")
        existing = next(
            (
                issue
                for issue in issues
                if issue.get("title") == title and "pull_request" not in issue
            ),
            None,
        )
        content = f"{body}\n\nRun: {run_url()}\n"
        if existing:
            api_request("POST", f"/repos/{FORK_REPOSITORY}/issues/{existing['number']}/comments", {"body": content})
        else:
            api_request("POST", f"/repos/{FORK_REPOSITORY}/issues", {"title": title, "body": content})
        print(f"Reported automation problem: {title}")
    except Exception as error:
        print(f"Could not report automation issue: {error}", file=sys.stderr)


def merge_ref(ref: str, stage: str) -> bool:
    result = git("merge", "--no-ff", "--no-edit", ref, check=False)
    if result.returncode == 0:
        return True
    conflicts = git("diff", "--name-only", "--diff-filter=U", check=False).stdout.splitlines()
    git("merge", "--abort", check=False)
    escaped = "\n".join(f"- `{name.replace('`', '')}`" for name in conflicts) or "- (Git reported no conflicted files)"
    report_issue(
        f"Upstream automation blocked: {stage}",
        "The automatic merge was stopped and the conflicted merge was aborted; "
        "it did not change `main`.\n\n"
        f"Conflicted files:\n{escaped}\n\n"
        "Resolve the merge manually, push `main`, then run the workflow again.",
    )
    print(f"Merge conflict while {stage}; main was left unchanged.", file=sys.stderr)
    return False


def version_at(commit: str) -> str:
    package = json.loads(git_output("show", f"{commit}:client/package.json"))
    tauri = json.loads(git_output("show", f"{commit}:client/src-tauri/tauri.conf.json"))
    cargo = git_output("show", f"{commit}:client/src-tauri/Cargo.toml")
    match = re.search(r'(?ms)^\[package\].*?^version\s*=\s*"([^"]+)"', cargo)
    versions = {
        "client/package.json": str(package.get("version", "")),
        "client/src-tauri/tauri.conf.json": str(tauri.get("version", "")),
        "client/src-tauri/Cargo.toml": match.group(1) if match else "",
    }
    if len(set(versions.values())) != 1 or not next(iter(versions.values())):
        raise AutomationError(f"application version files disagree: {versions}")
    return next(iter(versions.values()))


def write_outputs(values: dict[str, Any]) -> None:
    destination = os.environ.get("GITHUB_OUTPUT")
    lines = [f"{key}={str(value).lower() if isinstance(value, bool) else value}" for key, value in values.items()]
    if destination:
        with open(destination, "a", encoding="utf-8") as output:
            output.write("\n".join(lines) + "\n")
    print(json.dumps(values, ensure_ascii=False, indent=2))


def prepare(args: argparse.Namespace) -> int:
    repository = os.environ.get("GITHUB_REPOSITORY", FORK_REPOSITORY)
    if repository != FORK_REPOSITORY:
        raise AutomationError(f"workflow is running in {repository}, expected {FORK_REPOSITORY}")
    if args.mode == "rebuild" and not args.version:
        raise AutomationError("rebuild mode requires an upstream version")
    if args.mode == "normal" and args.version:
        raise AutomationError("normal mode selects the newest pending release; omit the version")

    git("remote", "remove", "upstream", check=False)
    git("remote", "add", "upstream", f"https://github.com/{UPSTREAM_REPOSITORY}.git")
    git("fetch", "upstream", "main:refs/remotes/upstream/main")
    git("fetch", "origin", "--tags", "--force")

    if not merge_ref("refs/remotes/upstream/main", "syncing upstream main"):
        return 2
    git("push", "origin", "main")

    baseline = json.loads(BASELINE_PATH.read_text(encoding="utf-8"))
    if baseline.get("upstreamRepository") != UPSTREAM_REPOSITORY or baseline.get("forkRepository") != FORK_REPOSITORY:
        raise AutomationError("fork release baseline points at the wrong repositories")

    upstream_releases = api_list(f"/repos/{UPSTREAM_REPOSITORY}/releases")
    own_releases = api_list(f"/repos/{FORK_REPOSITORY}/releases")
    tags = git("tag", "--list").stdout.splitlines()
    selected = select_release(
        args.mode,
        args.version,
        upstream_releases,
        own_releases,
        tags,
        int(baseline["baselineReleaseId"]),
    )

    if selected is None:
        write_outputs({"has_release": False, "dry_run": args.mode == "dry-run"})
        print("Upstream is synced; no unpublished stable release was found.")
        return 0

    upstream_tag = selected["upstreamTag"]
    git("fetch", "upstream", f"refs/tags/{upstream_tag}:refs/remotes/upstream-tags/{upstream_tag}")
    release_ref = f"refs/remotes/upstream-tags/{upstream_tag}"
    if git("merge-base", "--is-ancestor", release_ref, "HEAD", check=False).returncode != 0:
        if not merge_ref(release_ref, f"merging upstream release {upstream_tag}"):
            return 2
        git("push", "origin", "main")

    existing_tag = selected["existingTag"]
    if existing_tag:
        commit = git_output("rev-list", "-n", "1", f"refs/tags/{existing_tag}")
    else:
        commit = git_output("rev-parse", "HEAD")

    actual_version = version_at(commit)
    if actual_version != selected["version"]:
        try:
            main_is_newer = version_tuple(actual_version) > version_tuple(selected["version"])
        except ValueError:
            main_is_newer = False
        if args.mode == "normal" and main_is_newer:
            write_outputs({"has_release": False, "dry_run": False})
            print(
                f"main is already at {actual_version}; upstream stable {selected['version']} is superseded"
            )
            return 0
        report_issue(
            f"Upstream release blocked: {selected['version']} version mismatch",
            f"The source selected for `{selected['ownTag']}` reports version "
            f"`{actual_version}`, but upstream released `{selected['version']}`. "
            "No Windows package was built.",
        )
        print(
            f"Version mismatch: source={actual_version}, upstream={selected['version']}",
            file=sys.stderr,
        )
        return 2

    dry_run = args.mode == "dry-run"
    if not dry_run and not existing_tag:
        git("tag", "-a", selected["ownTag"], commit, "-m", f"SayIt {selected['version']} Windows fork build")
        git("push", "origin", f"refs/tags/{selected['ownTag']}")

    write_outputs(
        {
            "has_release": True,
            "dry_run": dry_run,
            "version": selected["version"],
            "upstream_tag": upstream_tag,
            "own_tag": selected["ownTag"],
            "commit": commit,
        }
    )
    return 0


def manifest(args: argparse.Namespace) -> int:
    installer = Path(args.installer)
    value = make_manifest(args.version, args.tag, installer)
    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(value, ensure_ascii=False, indent=2))
    return 0


def verify_assets(args: argparse.Namespace) -> int:
    directory = Path(args.directory)
    manifest_path = directory / CHANNEL_FILE
    value = validate_manifest(json.loads(manifest_path.read_text(encoding="utf-8")))
    if value["version"] != args.version or value["tag"] != args.tag:
        raise AutomationError("update.json does not describe the selected release")
    installer = directory / expected_asset(args.version)
    if not installer.is_file():
        raise AutomationError(f"installer is missing: {installer}")
    actual = make_manifest(args.version, args.tag, installer)
    if actual["sha512"] != value["sha512"]:
        raise AutomationError("update.json SHA-512 does not match the installer")
    print(f"Verified {installer.name} and update.json for {args.tag}")
    return 0


def release_notes(args: argparse.Namespace) -> int:
    release = json.loads(Path(args.input).read_text(encoding="utf-8"))
    if release.get("tag_name") != args.upstream_tag:
        raise AutomationError("upstream release metadata belongs to a different tag")
    title = release.get("name") or release["tag_name"]
    body = release.get("body") or ""
    Path(args.title_file).write_text(str(title), encoding="utf-8")
    Path(args.body_file).write_text(str(body), encoding="utf-8")
    return 0


def verify_release(args: argparse.Namespace) -> int:
    release = json.loads(Path(args.release_json).read_text(encoding="utf-8"))
    if not release.get("isDraft"):
        raise AutomationError(f"release {args.tag} is already public")
    names = {asset.get("name") for asset in release.get("assets", [])}
    expected = {CHANNEL_FILE, expected_asset(args.version)}
    if names != expected:
        raise AutomationError(f"draft assets are {sorted(names)}, expected {sorted(expected)}")
    print(f"Verified draft release {args.tag} has exactly the Windows installer and update manifest")
    return 0


def download_asset(asset: dict[str, Any]) -> bytes:
    url = asset.get("browser_download_url")
    if not isinstance(url, str):
        raise AutomationError("release asset has no download URL")
    request = urllib.request.Request(url, headers={"User-Agent": "SayIt-fork-release"})
    with urllib.request.urlopen(request, timeout=30) as response:
        return response.read()


def channel_manifest(releases: list[dict[str, Any]]) -> dict[str, Any] | None:
    candidates = []
    for release in releases:
        if release.get("draft") or release.get("prerelease"):
            continue
        parsed = parse_own_tag(str(release.get("tag_name", "")))
        if parsed is not None:
            candidates.append((parsed, release))
    candidates.sort(key=lambda item: item[0], reverse=True)
    if not candidates:
        return None
    _, release = candidates[0]
    assets = release.get("assets") or []
    asset = next((item for item in assets if item.get("name") == CHANNEL_FILE), None)
    version = ".".join(str(part) for part in parse_own_tag(release["tag_name"])[0])  # type: ignore[index]
    installer_name = expected_asset(version)
    if asset is None or not any(item.get("name") == installer_name for item in assets):
        raise AutomationError(f"latest fork release {release['tag_name']} has incomplete assets")
    value = validate_manifest(json.loads(download_asset(asset).decode("utf-8")))
    if value["tag"] != release["tag_name"]:
        raise AutomationError(f"asset update.json does not match release {release['tag_name']}")
    return value


def update_channel(args: argparse.Namespace) -> int:
    releases = api_list(f"/repos/{FORK_REPOSITORY}/releases")
    value = channel_manifest(releases)
    if value is None:
        print("No published fork release has a complete update manifest; channel is unchanged.")
        return 0

    parent_result = git("fetch", "origin", CHANNEL_BRANCH, check=False)
    parent = None
    current_value = None
    if parent_result.returncode == 0:
        parent = git_output("rev-parse", "FETCH_HEAD")
        current = git("show", f"{parent}:{CHANNEL_FILE}", check=False)
        if current.returncode == 0:
            try:
                current_value = validate_manifest(json.loads(current.stdout))
            except (ValueError, json.JSONDecodeError):
                current_value = None
            if current_value == value:
                print(f"{CHANNEL_BRANCH} already points at {value['tag']}.")
                return 0
    if current_value is not None:
        current_identity = parse_own_tag(current_value["tag"])
        candidate_identity = parse_own_tag(value["tag"])
        if current_identity is not None and candidate_identity is not None and current_identity > candidate_identity:
            print(f"{CHANNEL_BRANCH} already points at newer release {current_value['tag']}.")
            return 0

    content = (json.dumps(value, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    with tempfile.NamedTemporaryFile(delete=False) as handle:
        handle.write(content)
        blob_path = handle.name
    try:
        blob = git_output("hash-object", "-w", blob_path)
    finally:
        Path(blob_path).unlink(missing_ok=True)

    with tempfile.TemporaryDirectory() as temporary:
        index = str(Path(temporary) / "index")
        env = os.environ.copy()
        env["GIT_INDEX_FILE"] = index
        git("read-tree", "--empty", env=env)
        git("update-index", "--add", "--cacheinfo", f"100644,{blob},{CHANNEL_FILE}", env=env)
        tree = git("write-tree", env=env).stdout.strip()
    commit_args = ["commit-tree", tree, "-m", f"Update Windows release channel to {value['tag']}"]
    if parent:
        commit_args.extend(["-p", parent])
    commit = git_output(*commit_args)
    git("push", "origin", f"{commit}:refs/heads/{CHANNEL_BRANCH}")
    print(f"Updated {CHANNEL_BRANCH} to {value['tag']}.")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser()
    subparsers = parser.add_subparsers(dest="command", required=True)

    prepare_parser = subparsers.add_parser("prepare")
    prepare_parser.add_argument("--mode", choices=["normal", "dry-run", "rebuild"], required=True)
    prepare_parser.add_argument("--version")
    prepare_parser.set_defaults(function=prepare)

    manifest_parser = subparsers.add_parser("manifest")
    manifest_parser.add_argument("--version", required=True)
    manifest_parser.add_argument("--tag", required=True)
    manifest_parser.add_argument("--installer", required=True)
    manifest_parser.add_argument("--output", required=True)
    manifest_parser.set_defaults(function=manifest)

    verify_parser = subparsers.add_parser("verify-assets")
    verify_parser.add_argument("--version", required=True)
    verify_parser.add_argument("--tag", required=True)
    verify_parser.add_argument("--directory", required=True)
    verify_parser.set_defaults(function=verify_assets)

    notes_parser = subparsers.add_parser("release-notes")
    notes_parser.add_argument("--input", required=True)
    notes_parser.add_argument("--upstream-tag", required=True)
    notes_parser.add_argument("--title-file", required=True)
    notes_parser.add_argument("--body-file", required=True)
    notes_parser.set_defaults(function=release_notes)

    release_parser = subparsers.add_parser("verify-release")
    release_parser.add_argument("--release-json", required=True)
    release_parser.add_argument("--version", required=True)
    release_parser.add_argument("--tag", required=True)
    release_parser.set_defaults(function=verify_release)

    channel_parser = subparsers.add_parser("channel")
    channel_parser.set_defaults(function=update_channel)
    return parser


def main() -> int:
    args = build_parser().parse_args()
    try:
        return int(args.function(args))
    except AutomationError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
