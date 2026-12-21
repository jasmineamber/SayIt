use super::{
    normalize_identity, AppIdentityKind, AppListEntry, BlacklistEntry, ForegroundSnapshot,
    RuntimeIdentity,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{DynamicImage, ImageFormat, RgbaImage};
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::Cursor;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, BOOL, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, HWND, LPARAM,
};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, FILE_ATTRIBUTE_NORMAL,
};
use windows::Win32::Storage::Packaging::Appx::{GetApplicationUserModelId, GetPackageFamilyName};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHFILEINFOW, SHGFI_DISPLAYNAME, SHGFI_ICON, SHGFI_LARGEICON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumWindows, FindWindowExW, GetIconInfo, GetWindow, GetWindowThreadProcessId,
    IsWindowVisible, GW_OWNER, HICON, ICONINFO,
};

const APPLICATION_FRAME_HOST: &str = "applicationframehost.exe";

fn wide(value: &str) -> Vec<u16> {
    std::ffi::OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn wide_string(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end]).trim().to_string()
}

pub(super) fn resolve_snapshot_identity(snapshot: ForegroundSnapshot) -> Option<RuntimeIdentity> {
    resolve_process(snapshot.hwnd(), snapshot.pid()).map(|app| app.identity)
}

pub(super) fn list_running_apps() -> Vec<AppListEntry> {
    let windows = enumerate_top_level_windows();
    let mut by_identity: HashMap<RuntimeIdentity, AppListEntry> = HashMap::new();

    for hwnd in windows {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == 0 {
            continue;
        }
        let Some(app) = resolve_process(hwnd, pid) else {
            continue;
        };
        by_identity
            .entry(app.identity.clone())
            .or_insert_with(|| AppListEntry {
                identity_kind: app.identity.kind,
                identity: app.identity.value,
                display_name: app.display_name,
                executable_name: app.executable_name,
                icon_data_url: app.icon_data_url,
            });
    }

    let mut apps: Vec<_> = by_identity.into_values().collect();
    apps.sort_by(|left, right| {
        left.display_name
            .to_lowercase()
            .cmp(&right.display_name.to_lowercase())
            .then_with(|| left.identity.cmp(&right.identity))
    });
    apps
}

pub(super) fn resolve_entry_icon(entry: &BlacklistEntry) -> Option<String> {
    match entry.identity_kind {
        AppIdentityKind::Executable => icon_data_url(Path::new(&entry.identity)),
        AppIdentityKind::Packaged => None,
    }
}

struct ResolvedProcess {
    identity: RuntimeIdentity,
    display_name: String,
    executable_name: Option<String>,
    icon_data_url: Option<String>,
}

fn resolve_process(hwnd: HWND, original_pid: u32) -> Option<ResolvedProcess> {
    let pid = effective_process_id(hwnd, original_pid);
    let path = query_process_path(pid)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty());
    let packaged_identity = query_packaged_identity(pid);

    let (identity, display_name, executable_name, icon_data_url) =
        if let Some(app_id) = packaged_identity {
            let identity = RuntimeIdentity {
                kind: AppIdentityKind::Packaged,
                value: normalize_identity(AppIdentityKind::Packaged, &app_id),
            };
            let display_name = path
                .as_deref()
                .map(resolve_display_name)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| {
                    app_id
                        .rsplit('!')
                        .next()
                        .unwrap_or(&app_id)
                        .trim()
                        .to_string()
                });
            let executable_name = path
                .as_deref()
                .and_then(|value| value.file_name())
                .map(|value| value.to_string_lossy().to_string());
            let icon = path.as_deref().and_then(icon_data_url);
            (identity, display_name, executable_name, icon)
        } else {
            let path = path?;
            let identity = RuntimeIdentity {
                kind: AppIdentityKind::Executable,
                value: normalize_identity(AppIdentityKind::Executable, &path.to_string_lossy()),
            };
            let display_name = resolve_display_name(&path);
            let executable_name = path
                .file_name()
                .map(|value| value.to_string_lossy().to_string());
            let icon = icon_data_url(&path);
            (identity, display_name, executable_name, icon)
        };

    Some(ResolvedProcess {
        identity,
        display_name,
        executable_name,
        icon_data_url,
    })
}

fn effective_process_id(hwnd: HWND, original_pid: u32) -> u32 {
    let Some(path) = query_process_path(original_pid) else {
        return original_pid;
    };
    let is_frame_host = Path::new(&path)
        .file_name()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case(APPLICATION_FRAME_HOST));
    if !is_frame_host {
        return original_pid;
    }

    unsafe {
        let class_name = wide("Windows.UI.Core.CoreWindow");
        let Ok(child) = FindWindowExW(
            hwnd,
            HWND::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
        ) else {
            return original_pid;
        };
        if child.0.is_null() {
            return original_pid;
        }
        let mut child_pid = 0u32;
        GetWindowThreadProcessId(child, Some(&mut child_pid));
        if child_pid == 0 {
            original_pid
        } else {
            child_pid
        }
    }
}

fn query_process_path(pid: u32) -> Option<String> {
    let path = crate::context::get_process_path(pid);
    if path.is_empty() {
        None
    } else {
        Some(path)
    }
}

fn query_packaged_identity(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let family_name = query_package_family_name(handle);
        if family_name.is_none() {
            let _ = CloseHandle(handle);
            return None;
        }
        let app_id = query_application_user_model_id(handle)
            .filter(|value| !value.is_empty())
            .or(family_name);
        let _ = CloseHandle(handle);
        app_id
    }
}

unsafe fn query_package_family_name(handle: HANDLE) -> Option<String> {
    let mut length = 0u32;
    let first = GetPackageFamilyName(handle, &mut length, PWSTR::null());
    if first != ERROR_SUCCESS && first != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    if length == 0 {
        return None;
    }
    let mut buffer = vec![0u16; length as usize];
    let result = GetPackageFamilyName(handle, &mut length, PWSTR(buffer.as_mut_ptr()));
    if result != ERROR_SUCCESS {
        return None;
    }
    let value = wide_string(&buffer);
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

unsafe fn query_application_user_model_id(handle: HANDLE) -> Option<String> {
    let mut length = 0u32;
    let first = GetApplicationUserModelId(handle, &mut length, PWSTR::null());
    if first != ERROR_SUCCESS && first != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }
    if length == 0 {
        return None;
    }
    let mut buffer = vec![0u16; length as usize];
    let result = GetApplicationUserModelId(handle, &mut length, PWSTR(buffer.as_mut_ptr()));
    if result != ERROR_SUCCESS {
        return None;
    }
    let value = wide_string(&buffer);
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

fn enumerate_top_level_windows() -> Vec<HWND> {
    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let windows = &mut *(lparam.0 as *mut Vec<HWND>);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        if GetWindow(hwnd, GW_OWNER)
            .map(|owner| !owner.0.is_null())
            .unwrap_or(false)
        {
            return BOOL(1);
        }
        windows.push(hwnd);
        BOOL(1)
    }

    let mut windows: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(callback), LPARAM((&mut windows as *mut _) as isize));
    }
    windows
}

fn resolve_display_name(path: &Path) -> String {
    if let Some(name) = shell_display_name(path) {
        if !name.is_empty() {
            return name;
        }
    }
    for key in ["ProductName", "FileDescription"] {
        if let Some(name) = version_string(path, key) {
            if !name.is_empty() {
                return name;
            }
        }
    }
    path.file_stem()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

fn shell_display_name(path: &Path) -> Option<String> {
    let path = wide_path(path);
    unsafe {
        let mut info = SHFILEINFOW::default();
        let result = SHGetFileInfoW(
            PCWSTR(path.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_DISPLAYNAME,
        );
        if result == 0 {
            return None;
        }
        let name = wide_string(&info.szDisplayName);
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }
}

fn version_string(path: &Path, key: &str) -> Option<String> {
    let path = wide_path(path);
    unsafe {
        let mut ignored = 0u32;
        let size = GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), Some(&mut ignored));
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        GetFileVersionInfoW(
            PCWSTR(path.as_ptr()),
            0,
            size,
            block.as_mut_ptr().cast::<c_void>(),
        )
        .ok()?;

        let translations_key = wide(r"\VarFileInfo\Translation");
        let mut translations_ptr: *mut c_void = std::ptr::null_mut();
        let mut translations_len = 0u32;
        if !VerQueryValueW(
            block.as_ptr().cast::<c_void>(),
            PCWSTR(translations_key.as_ptr()),
            &mut translations_ptr,
            &mut translations_len,
        )
        .as_bool()
        {
            return None;
        }
        if translations_ptr.is_null() || translations_len < 4 {
            return None;
        }
        let translations = std::slice::from_raw_parts(
            translations_ptr.cast::<u32>(),
            translations_len as usize / size_of::<u32>(),
        );
        for translation in translations {
            let language = (*translation & 0xffff) as u16;
            let codepage = (*translation >> 16) as u16;
            let query = wide(&format!(
                r"\StringFileInfo\{language:04X}{codepage:04X}\{key}"
            ));
            let mut value_ptr: *mut c_void = std::ptr::null_mut();
            let mut value_len = 0u32;
            if VerQueryValueW(
                block.as_ptr().cast::<c_void>(),
                PCWSTR(query.as_ptr()),
                &mut value_ptr,
                &mut value_len,
            )
            .as_bool()
                && !value_ptr.is_null()
                && value_len >= 2
            {
                let units = value_len as usize / size_of::<u16>();
                let slice = std::slice::from_raw_parts(value_ptr.cast::<u16>(), units);
                let value = wide_string(slice);
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
    }
    None
}

fn icon_data_url(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let wide = wide_path(path);
    unsafe {
        let mut info = SHFILEINFOW::default();
        let result = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if result == 0 || info.hIcon.0.is_null() {
            return None;
        }
        let png = icon_to_png(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        png.map(|bytes| format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
    }
}

unsafe fn icon_to_png(icon: HICON) -> Option<Vec<u8>> {
    let mut icon_info = ICONINFO::default();
    GetIconInfo(icon, &mut icon_info).ok()?;
    let color = icon_info.hbmColor;
    let mask = icon_info.hbmMask;
    if color.0.is_null() {
        cleanup_icon_bitmaps(color, mask);
        return None;
    }

    let mut bitmap = BITMAP::default();
    let object_count = GetObjectW(
        HGDIOBJ(color.0),
        size_of::<BITMAP>() as i32,
        Some((&mut bitmap as *mut BITMAP).cast::<c_void>()),
    );
    if object_count == 0 || bitmap.bmWidth <= 0 || bitmap.bmHeight == 0 {
        cleanup_icon_bitmaps(color, mask);
        return None;
    }

    let width = bitmap.bmWidth as u32;
    let height = bitmap.bmHeight.unsigned_abs();
    if width > 256 || height > 256 {
        cleanup_icon_bitmaps(color, mask);
        return None;
    }

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let hdc: HDC = GetDC(None);
    if hdc.0.is_null() {
        cleanup_icon_bitmaps(color, mask);
        return None;
    }
    let copied = GetDIBits(
        hdc,
        color,
        0,
        height,
        Some(pixels.as_mut_ptr().cast::<c_void>()),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, hdc);
    if copied == 0 {
        cleanup_icon_bitmaps(color, mask);
        return None;
    }

    let mask_transparency = read_icon_mask(mask, width, height);
    let has_alpha = pixels.chunks_exact(4).any(|pixel| pixel[3] != 0);
    let mut rgba = vec![0u8; pixels.len()];
    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
        let mut alpha = pixel[3];
        if !has_alpha {
            alpha = if mask_transparency
                .as_ref()
                .is_some_and(|mask| mask.get(index).copied().unwrap_or(false))
            {
                0
            } else {
                255
            };
        }
        let (blue, green, red) = if alpha > 0 && alpha < 255 {
            (
                ((pixel[0] as u16 * 255) / alpha as u16).min(255) as u8,
                ((pixel[1] as u16 * 255) / alpha as u16).min(255) as u8,
                ((pixel[2] as u16 * 255) / alpha as u16).min(255) as u8,
            )
        } else {
            (pixel[0], pixel[1], pixel[2])
        };
        let offset = index * 4;
        rgba[offset] = red;
        rgba[offset + 1] = green;
        rgba[offset + 2] = blue;
        rgba[offset + 3] = alpha;
    }

    cleanup_icon_bitmaps(color, mask);
    let image = RgbaImage::from_raw(width, height, rgba)?;
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .ok()?;
    Some(output.into_inner())
}

unsafe fn read_icon_mask(mask: HBITMAP, width: u32, height: u32) -> Option<Vec<bool>> {
    if mask.0.is_null() {
        return None;
    }
    let stride = ((width + 31) / 32 * 4) as usize;
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 1,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = vec![0u8; stride * height as usize];
    let hdc = GetDC(None);
    if hdc.0.is_null() {
        return None;
    }
    let copied = GetDIBits(
        hdc,
        mask,
        0,
        height,
        Some(bits.as_mut_ptr().cast::<c_void>()),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, hdc);
    if copied == 0 {
        return None;
    }
    let mut transparent = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let byte = bits[y * stride + x / 8];
            transparent.push((byte & (1 << (7 - (x % 8)))) != 0);
        }
    }
    Some(transparent)
}

unsafe fn cleanup_icon_bitmaps(color: HBITMAP, mask: HBITMAP) {
    if !color.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(color.0));
    }
    if !mask.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(mask.0));
    }
}
