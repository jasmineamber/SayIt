import { useEffect, useMemo, useState } from 'react'
import {
  AppWindow,
  Info,
  Plus,
  RefreshCw,
  Search,
  ShieldCheck,
  X,
} from 'lucide-react'
import { Card, CardContent } from '@/components/ui/card'
import { Feedback } from '@/components/ui/feedback'
import { Modal } from '@/components/ui/modal'
import { useT } from '@/i18n/useT'
import {
  getVoiceInputBlacklist,
  listBlacklistApps,
  saveVoiceInputBlacklist,
  type BlacklistApp,
  type BlacklistEntry,
} from '@/services/appBlacklist'
import { cn } from '@/lib/utils'

function appKey(app: Pick<BlacklistEntry, 'identityKind' | 'identity'>) {
  return `${app.identityKind}:${app.identity}`
}

function toEntry(app: BlacklistApp): BlacklistEntry {
  return {
    identityKind: app.identityKind,
    identity: app.identity,
    displayName: app.displayName,
    executableName: app.executableName,
  }
}

function AppIcon({ app, className }: { app: BlacklistApp; className?: string }) {
  if (app.iconDataUrl) {
    return (
      <img
        src={app.iconDataUrl}
        alt=""
        aria-hidden="true"
        draggable={false}
        className={cn('h-9 w-9 shrink-0 rounded-lg object-contain', className)}
      />
    )
  }
  return (
    <span
      aria-hidden="true"
      className={cn(
        'grid h-9 w-9 shrink-0 place-items-center rounded-lg border border-border bg-muted/50 text-muted-foreground',
        className,
      )}
    >
      <AppWindow className="h-[18px] w-[18px]" />
    </span>
  )
}

export default function AppBlacklistSection() {
  const t = useT()
  const [entries, setEntries] = useState<BlacklistApp[]>([])
  const [loading, setLoading] = useState(true)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState('')
  const [pickerOpen, setPickerOpen] = useState(false)
  const [candidates, setCandidates] = useState<BlacklistApp[]>([])
  const [candidatesLoading, setCandidatesLoading] = useState(false)
  const [query, setQuery] = useState('')
  const [selected, setSelected] = useState<Set<string>>(new Set())

  const addedKeys = useMemo(() => new Set(entries.map(appKey)), [entries])
  const selectedApps = useMemo(
    () => candidates.filter((app) => selected.has(appKey(app)) && !addedKeys.has(appKey(app))),
    [addedKeys, candidates, selected],
  )
  const filteredCandidates = useMemo(() => {
    const needle = query.trim().toLocaleLowerCase()
    if (!needle) return candidates
    return candidates.filter((app) =>
      `${app.displayName} ${app.executableName ?? ''} ${app.identity}`
        .toLocaleLowerCase()
        .includes(needle),
    )
  }, [candidates, query])

  useEffect(() => {
    let disposed = false
    void getVoiceInputBlacklist()
      .then((items) => {
        if (!disposed) setEntries(items)
      })
      .catch((reason) => {
        if (!disposed) setError(String(reason))
      })
      .finally(() => {
        if (!disposed) setLoading(false)
      })
    return () => {
      disposed = true
    }
  }, [])

  const persist = async (next: BlacklistApp[]) => {
    setSaving(true)
    setError('')
    try {
      const saved = await saveVoiceInputBlacklist(next.map(toEntry))
      setEntries(saved)
      return true
    } catch (reason) {
      setError(String(reason))
      return false
    } finally {
      setSaving(false)
    }
  }

  const refreshCandidates = async () => {
    setCandidatesLoading(true)
    setError('')
    try {
      setCandidates(await listBlacklistApps())
    } catch (reason) {
      setError(String(reason))
    } finally {
      setCandidatesLoading(false)
    }
  }

  const openPicker = () => {
    setPickerOpen(true)
    setQuery('')
    setSelected(new Set())
    void refreshCandidates()
  }

  const closePicker = () => {
    if (saving) return
    setPickerOpen(false)
    setSelected(new Set())
    setError('')
  }

  const addSelected = async () => {
    if (selectedApps.length === 0) return
    const ok = await persist([...entries, ...selectedApps])
    if (ok) {
      setPickerOpen(false)
      setSelected(new Set())
    }
  }

  const toggleSelected = (key: string, checked: boolean) => {
    setSelected((current) => {
      const next = new Set(current)
      if (checked) next.add(key)
      else next.delete(key)
      return next
    })
  }

  return (
    <>
      <Card>
        <CardContent className="p-6">
          <div className="flex items-start justify-between gap-4">
            <div className="min-w-0">
              <h2 className="text-lg font-semibold">{t('settings.appBlacklist.title')}</h2>
              <p className="mb-4 mt-1 text-xs leading-relaxed text-muted-foreground">
                {t('settings.appBlacklist.description')}
              </p>
            </div>
            {entries.length > 0 && (
              <button
                type="button"
                onClick={openPicker}
                className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-md border border-input-border bg-input-bg px-3 text-xs font-medium transition-colors hover:bg-accent"
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                {t('settings.appBlacklist.add')}
              </button>
            )}
          </div>

          {error && !pickerOpen && (
            <Feedback className="mb-3" tone="error" message={t('settings.appBlacklist.loadFailed')} detail={error} />
          )}

          {loading ? (
            <p className="py-8 text-center text-xs text-muted-foreground">
              {t('settings.appBlacklist.loading')}
            </p>
          ) : entries.length === 0 ? (
            <div className="flex flex-col items-center rounded-xl border border-dashed border-border bg-muted/20 px-4 py-7 text-center">
              <span className="mb-3 grid h-10 w-10 place-items-center rounded-xl border border-border bg-card text-muted-foreground">
                <ShieldCheck className="h-5 w-5" aria-hidden="true" />
              </span>
              <p className="text-sm font-medium">{t('settings.appBlacklist.emptyTitle')}</p>
              <p className="mb-3 mt-1 max-w-sm text-xs leading-relaxed text-muted-foreground">
                {t('settings.appBlacklist.emptyDescription')}
              </p>
              <button
                type="button"
                onClick={openPicker}
                className="inline-flex h-8 items-center gap-1.5 rounded-md border border-input-border bg-input-bg px-3 text-xs font-medium transition-colors hover:bg-accent"
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                {t('settings.appBlacklist.emptyAction')}
              </button>
            </div>
          ) : (
            <div className="overflow-hidden rounded-xl border border-border bg-card">
              {entries.map((app, index) => (
                <div
                  key={appKey(app)}
                  className={cn(
                    'grid grid-cols-[36px_minmax(0,1fr)_32px] items-center gap-3 px-3 py-2.5',
                    index > 0 && 'border-t border-border',
                  )}
                >
                  <AppIcon app={app} />
                  <div className="min-w-0">
                    <p className="truncate text-sm font-medium">{app.displayName}</p>
                    <p className="mt-0.5 truncate text-[11px] text-muted-foreground">
                      {app.executableName || app.identity}
                    </p>
                  </div>
                  <button
                    type="button"
                    disabled={saving}
                    onClick={() => void persist(entries.filter((item) => appKey(item) !== appKey(app)))}
                    aria-label={t('settings.appBlacklist.removeAria', { name: app.displayName })}
                    className="grid h-8 w-8 place-items-center rounded-md text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-50"
                  >
                    <X className="h-4 w-4" aria-hidden="true" />
                  </button>
                </div>
              ))}
            </div>
          )}

          <div className="mt-3 flex items-start gap-2 text-[11px] leading-relaxed text-muted-foreground">
            <Info className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{t('settings.appBlacklist.note')}</span>
          </div>
        </CardContent>
      </Card>

      {pickerOpen && (
        <Modal
          title={t('settings.appBlacklist.modalTitle')}
          onClose={closePicker}
          locked={saving}
          showCloseButton
          panelClassName="w-[560px]"
        >
          <p className="mb-4 mt-1 text-xs leading-relaxed text-muted-foreground">
            {t('settings.appBlacklist.modalDescription')}
          </p>

          <div className="flex gap-2">
            <label className="relative min-w-0 flex-1">
              <Search className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
              <input
                data-modal-autofocus
                type="search"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder={t('settings.appBlacklist.searchPlaceholder')}
                aria-label={t('settings.appBlacklist.searchAria')}
                className="h-9 w-full rounded-md border border-input-border bg-input-bg pl-9 pr-3 text-xs outline-none focus-visible:ring-2 focus-visible:ring-ring"
              />
            </label>
            <button
              type="button"
              disabled={candidatesLoading || saving}
              onClick={() => void refreshCandidates()}
              className="inline-flex h-9 shrink-0 items-center gap-1.5 rounded-md border border-input-border bg-input-bg px-3 text-xs font-medium transition-colors hover:bg-accent disabled:pointer-events-none disabled:opacity-50"
            >
              <RefreshCw className={cn('h-3.5 w-3.5', candidatesLoading && 'animate-spin')} aria-hidden="true" />
              {t('settings.appBlacklist.refresh')}
            </button>
          </div>

          <p className="mb-2 mt-4 text-[11px] font-medium text-muted-foreground">
            {t('settings.appBlacklist.runningLabel')}
          </p>
          <div className="max-h-[320px] overflow-y-auto rounded-lg border border-border">
            {candidatesLoading ? (
              <p className="px-4 py-8 text-center text-xs text-muted-foreground">
                {t('settings.appBlacklist.loadingApps')}
              </p>
            ) : filteredCandidates.length === 0 ? (
              <p className="px-4 py-8 text-center text-xs leading-relaxed text-muted-foreground">
                {query.trim()
                  ? t('settings.appBlacklist.noResults')
                  : t('settings.appBlacklist.noApps')}
              </p>
            ) : filteredCandidates.map((app, index) => {
              const key = appKey(app)
              const added = addedKeys.has(key)
              return (
                <label
                  key={key}
                  className={cn(
                    'grid grid-cols-[18px_36px_minmax(0,1fr)_auto] items-center gap-3 px-3 py-2.5',
                    index > 0 && 'border-t border-border',
                    added ? 'cursor-default opacity-55' : 'cursor-pointer hover:bg-accent/50',
                  )}
                >
                  <input
                    type="checkbox"
                    checked={added || selected.has(key)}
                    disabled={added || saving}
                    onChange={(event) => toggleSelected(key, event.target.checked)}
                    aria-label={app.displayName}
                    className="h-4 w-4 accent-primary"
                  />
                  <AppIcon app={app} />
                  <span className="min-w-0">
                    <span className="block truncate text-sm font-medium">{app.displayName}</span>
                    <span className="mt-0.5 block truncate text-[11px] text-muted-foreground">
                      {app.executableName || app.identity}
                    </span>
                  </span>
                  {added && (
                    <span className="rounded-md bg-muted px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground">
                      {t('settings.appBlacklist.added')}
                    </span>
                  )}
                </label>
              )
            })}
          </div>

          {error && (
            <Feedback className="mt-3" tone="error" message={t('settings.appBlacklist.saveFailed')} detail={error} />
          )}

          <div className="mt-4 flex items-center justify-between gap-3 border-t border-border pt-4">
            <span className="text-[11px] leading-relaxed text-muted-foreground">
              {t('settings.appBlacklist.effectiveHint')}
            </span>
            <div className="flex shrink-0 gap-2">
              <button
                type="button"
                disabled={saving}
                onClick={closePicker}
                className="h-8 rounded-md border border-input-border bg-input-bg px-3 text-xs font-medium transition-colors hover:bg-accent disabled:pointer-events-none disabled:opacity-50"
              >
                {t('settings.appBlacklist.cancel')}
              </button>
              <button
                type="button"
                disabled={selectedApps.length === 0 || saving}
                onClick={() => void addSelected()}
                className="h-8 rounded-md bg-primary px-3 text-xs font-medium text-primary-foreground transition-opacity hover:opacity-90 disabled:pointer-events-none disabled:opacity-45"
              >
                {selectedApps.length > 0
                  ? t('settings.appBlacklist.addCount', { count: selectedApps.length })
                  : t('settings.appBlacklist.addSelected')}
              </button>
            </div>
          </div>
        </Modal>
      )}
    </>
  )
}
