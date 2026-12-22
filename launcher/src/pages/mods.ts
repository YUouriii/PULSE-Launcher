import { setNotice } from '../feedback'
import { icons } from '../controls'
import { t } from '../i18n'
import {
  formatModCategory,
  onlineModCategories,
  onlineModMatches,
  renderModDetail,
  renderMods,
  renderOnlineModCard,
  type ModChange,
  type ModDetail,
  type ModList,
  type OnlineMod,
} from '../mods'
import { saveConfig } from '../persistence'
import { el, isBusyProcess } from '../render'
import { esc } from '../ui'
import { state } from '../state'
import { type Page, views } from '../views'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { open } from '@tauri-apps/plugin-dialog'

type InstallResult = { installed: string[]; folder: string }

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

function modsLocked(): boolean {
  return state.modsBusy || isBusyProcess() || state.stopping || state.runtimeBusy || state.updateInstalling
}

function lookupModImage(url: string) {
  return state.modImages.get(url)
}

async function refreshMods(): Promise<void> {
  const id = ++state.modsRequest
  const root = state.config.paths.larpExe
  const extra = state.config.paths.modsDir
  try {
    const next = await invoke<ModList>('list_mods', { config: state.config })
    if (id !== state.modsRequest || root !== state.config.paths.larpExe || extra !== state.config.paths.modsDir) return
    state.mods = next
    if (state.tab === 'Mods') views.renderPane()
  } catch (error) {
    if (id === state.modsRequest && state.tab === 'Mods') setNotice(error, true)
  }
}

async function changeMods(action: () => Promise<unknown>): Promise<void> {
  if (modsLocked()) { views.renderPane(); return }
  state.modsBusy = true
  ++state.modsRequest
  const focusId = document.activeElement?.id
  if (state.tab === 'Mods') views.renderPane()
  try {
    await action()
  } catch (error) {
    setNotice(error, true)
  } finally {
    state.modsBusy = false
    state.runtimeAuto?.settled()
    await refreshMods()
    if (state.tab === 'Mods' && focusId && document.activeElement === document.body) el(focusId)?.focus({ preventScroll: true })
  }
}

async function setMod(change: ModChange, enabled: boolean): Promise<void> {
  switch (change.kind) {
    case 'native': {
      const previous = state.config.launch.disableNativeMods
      state.config.launch.disableNativeMods = !enabled
      try { await saveConfig('Native mods') }
      catch (error) { state.config.launch.disableNativeMods = previous; throw error }
      break
    }
    case 'file':
      await invoke('toggle_mod', { config: state.config, path: change.path, enabled })
      break
    case 'vise':
      await invoke('toggle_vise', { config: state.config, enabled })
      break
    case 'plugin':
    case 'script':
      await invoke('toggle_vise_item', { config: state.config, kind: change.kind, name: change.name, enabled })
  }
}

async function chooseModFolder(clear: boolean): Promise<void> {
  const old = state.config.paths.modsDir
  const selected = clear ? '' : await open({ directory: true, multiple: false, defaultPath: old || undefined })
  if (typeof selected !== 'string') return
  state.config.paths.modsDir = selected ? await invoke<string>('check_mods_dir', { config: state.config, path: selected }) : ''
  try { await saveConfig('Extra mods folder') }
  catch (error) { state.config.paths.modsDir = old; throw error }
}

async function refreshOnlineMods(): Promise<void> {
  if (state.onlineModsBusy) return
  state.onlineModsBusy = true
  state.onlineModsError = undefined
  for (const [url, entry] of state.modImages) {
    if (entry.status === 'error') state.modImages.delete(url)
  }
  if (state.tab === 'Mods') views.renderPane()
  try {
    state.onlineMods = await invoke<OnlineMod[]>('fetch_mods')
  } catch (error) {
    state.onlineModsError = errorText(error)
  } finally {
    state.onlineModsBusy = false
    if (state.tab === 'Mods') views.renderPane()
  }
}

function ensureOnlineMods(): void {
  if (state.onlineMods !== undefined || state.onlineModsBusy || state.onlineModsError !== undefined) return
  void refreshOnlineMods()
}

function renderOnlineMods(): string {
  const list = state.onlineMods ?? []
  const error = state.onlineModsError
  const retry = `<button type="button" class="btn sm" data-action="mods-online-refresh">${icons.refresh}${esc(t('Try again'))}</button>`
  let body: string
  if (state.onlineModsBusy && !list.length) {
    body = `<div class="mods-online-state" role="status">${icons.refresh}${esc(t('Loading online mods…'))}</div>`
  } else if (error && !list.length) {
    body = `<div class="mods-online-state is-error">
      <p>${esc(t('Could not load online mods.'))}</p>
      <p class="mods-online-detail"><bdi>${esc(error)}</bdi></p>
      ${retry}
    </div>`
  } else if (!list.length) {
    body = `<div class="mods-online-state"><p>${esc(t('No online mods found.'))}</p>${retry}</div>`
  } else {
    const categories = onlineModCategories(list)
    const selected = categories.includes(state.modCategory) ? state.modCategory : 'all'
    state.modCategory = selected
    const search = state.modSearch
    const filtered = selected !== 'all' || search.trim() !== ''
    const visible = list.filter(mod => onlineModMatches(mod, search, selected)).length
    const countText = filtered
      ? t('{0} of {1} mods', visible, list.length)
      : t('{0} mods', list.length)
    const options = [
      `<option value="all"${selected === 'all' ? ' selected' : ''}>${esc(t('All categories'))}</option>`,
      ...categories.map(category => `<option value="${esc(category)}"${category === selected ? ' selected' : ''}>${esc(formatModCategory(category))}</option>`),
    ].join('')
    const banner = error ? `<div class="mods-online-error" role="alert">
      <span><bdi>${esc(t('Could not load online mods.'))}</bdi> <small><bdi>${esc(error)}</bdi></small></span>
      ${retry}
    </div>` : ''
    const clearLabel = esc(t('Clear filters'))
    body = `${banner}
      <div class="mods-online-filters">
        <div class="mods-online-search">
          <span class="mods-online-search-icon" aria-hidden="true">${icons.search}</span>
          <input type="search" class="input" id="mods-online-search" data-mod-search value="${esc(search)}" placeholder="${esc(t('Search mods'))}" aria-label="${esc(t('Search mods'))}" autocomplete="off" spellcheck="false">
        </div>
        <div class="mods-online-category">
          <div class="select-wrap">
            <select class="select-native" id="mods-online-category" data-mod-category aria-label="${esc(t('Category'))}">
              ${options}
            </select>
            <span class="select-chevron" aria-hidden="true">${icons.chevron}</span>
          </div>
        </div>
        <span class="mods-online-count" id="mods-online-count" role="status" aria-live="polite">${esc(countText)}</span>
        <button type="button" class="btn sm ghost mods-online-clear" id="mods-online-clear" data-action="mods-online-clear"${filtered ? '' : ' hidden'}>${clearLabel}</button>
      </div>
      <div class="online-mods-grid" id="online-mods-grid"${visible ? '' : ' hidden'}>${list.map(mod => renderOnlineModCard(mod, lookupModImage, !onlineModMatches(mod, search, selected))).join('')}</div>
      <div class="mods-online-state mods-online-nomatch" id="mods-online-nomatch" role="status"${visible ? ' hidden' : ''}>
        <p>${esc(t('No mods match your filters.'))}</p>
        <button type="button" class="btn sm" data-action="mods-online-clear">${clearLabel}</button>
      </div>`
  }
  return `<section class="mods-online">
    <div class="mods-online-head">
      <div>
        <h2>${esc(t('Online mods'))}</h2>
        <p>${esc(t('Browse community mods from vicemods6.com and Chiev VI. Open a mod page to download files, then copy them into your mods folder.'))}</p>
      </div>
      <button type="button" class="btn sm" data-action="mods-online-refresh" ${state.onlineModsBusy ? 'disabled' : ''}>${icons.refresh}${esc(t('Refresh'))}</button>
    </div>
    ${body}
  </section>`
}

function applyOnlineFilters(): void {
  if (typeof document === 'undefined') return
  const grid = document.getElementById('online-mods-grid')
  if (!grid) return
  const cards = [...grid.querySelectorAll<HTMLElement>('[data-mod-id]')]
  const terms = state.modSearch.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean)
  const category = state.modCategory
  let visible = 0
  for (const card of cards) {
    const categories = (card.dataset.categories ?? '').split(' ').filter(Boolean)
    const matchesCategory = category === 'all' || categories.includes(category)
    const haystack = card.dataset.search ?? ''
    const matchesSearch = !terms.length || terms.every(term => haystack.includes(term))
    const show = matchesCategory && matchesSearch
    card.hidden = !show
    if (show) visible++
  }
  const total = cards.length
  const filtered = category !== 'all' || terms.length > 0
  const count = document.getElementById('mods-online-count')
  if (count) count.textContent = filtered ? t('{0} of {1} mods', visible, total) : t('{0} mods', total)
  grid.hidden = visible === 0
  const nomatch = document.getElementById('mods-online-nomatch')
  if (nomatch) nomatch.hidden = visible > 0
  const clear = document.getElementById('mods-online-clear')
  if (clear) clear.hidden = !filtered
}

function clearOnlineFilters(): void {
  state.modSearch = ''
  state.modCategory = 'all'
  if (typeof document !== 'undefined') {
    const input = document.getElementById('mods-online-search') as HTMLInputElement | null
    const select = document.getElementById('mods-online-category') as HTMLSelectElement | null
    if (input) input.value = ''
    if (select) select.value = 'all'
  }
  applyOnlineFilters()
}

function wireOnlineFilters(): void {
  if (typeof document === 'undefined') return
  const input = document.getElementById('mods-online-search') as HTMLInputElement | null
  if (input) input.oninput = () => {
    state.modSearch = input.value
    applyOnlineFilters()
  }
  const select = document.getElementById('mods-online-category') as HTMLSelectElement | null
  if (select) select.onchange = () => {
    state.modCategory = select.value || 'all'
    applyOnlineFilters()
  }
  applyOnlineFilters()
}

function renderCacheCard(): string {
  const c = state.cacheCheck
  let body: string
  if (!c) {
    body = `<button type="button" class="btn" data-action="cache-verify">${esc(t('Verify shader cache'))}</button>`
  } else if (c.ok) {
    body = `<p class="cache-result ok">${esc(t('Cache OK'))}</p>
      <div class="cache-actions"><button type="button" class="btn sm ghost" data-action="cache-verify">${esc(t('Re-check'))}</button></div>`
  } else {
    body = `<p class="cache-result bad">${esc(c.issues.join('; '))}</p>
      <div class="cache-actions">
        <button type="button" class="btn sm" data-action="cache-repair">${esc(t('Repair'))}</button>
        <button type="button" class="btn sm ghost" data-action="cache-verify">${esc(t('Re-check'))}</button>
      </div>`
  }
  return `<section class="side-card cache-card">
    <h2>${esc(t('Shader cache check'))}</h2>
    <p>${esc(t('Verify cached shaders before playing. Repair replaces missing files.'))}</p>
    ${body}
  </section>`
}

function renderDetailShell(content: string, title: string, page: string): string {
  return `<div class="mods-page mod-detail-page">
    <div class="page-head mod-detail-head">
      <div class="mod-detail-title">
        <button type="button" class="btn sm ghost mod-detail-back" id="mod-detail-back" data-action="mods-detail-back">${icons.chevron}<span>${esc(t('Back'))}</span></button>
        ${title ? `<div class="mod-detail-heading"><h1><bdi>${esc(title)}</bdi></h1></div>` : ''}
      </div>
      <div class="mod-detail-actions">
        <button type="button" class="btn sm ghost" data-action="mods-online-open" data-page="${esc(page)}">${icons.download}${esc(t('Open mod page'))}</button>
      </div>
    </div>
    ${content}
  </div>`
}

function renderDetailView(): string {
  const page = state.modDetailPage!
  const detail = state.modDetails.get(page)
  if (detail) {
    return renderModDetail(detail, {
      images: lookupModImage,
      galleryIndex: state.modGalleryIndex,
      busy: modsLocked(),
    })
  }
  const online = state.onlineMods?.find(mod => mod.pagePath === page)
  const title = online?.name ?? ''
  if (state.modDetailLoading) {
    return renderDetailShell(`<div class="mods-online-state" role="status">${icons.refresh}${esc(t('Loading mod details…'))}</div>`, title, page)
  }
  return renderDetailShell(`<div class="mods-online-state is-error">
      ${title ? `<p><bdi>${esc(title)}</bdi></p>` : ''}
      <p>${esc(t('Could not load mod details.'))}</p>
      ${state.modDetailError ? `<p class="mods-online-detail"><bdi>${esc(state.modDetailError)}</bdi></p>` : ''}
      <button type="button" class="btn sm" data-action="mods-online-detail" data-page="${esc(page)}" data-force="1">${icons.refresh}${esc(t('Try again'))}</button>
    </div>`, '', page)
}

function renderModsPage(): string {
  if (state.modDetailPage) return renderDetailView()
  return renderMods(state.mods, state.config.paths.modsDir, state.config.launch.disableNativeMods, modsLocked(), {
    aside: renderCacheCard(),
    below: renderOnlineMods(),
    installError: state.modInstallError,
    images: lookupModImage,
    dropActive: state.modDropActive,
    installing: state.modInstalling,
  })
}

async function openModDetail(page: string, force = false): Promise<void> {
  state.modDetailPage = page
  state.modGalleryIndex = 0
  state.modDetailError = undefined
  const cached = state.modDetails.get(page)
  state.modDetailLoading = !cached || force
  const id = ++state.modDetailRequest
  if (state.tab === 'Mods') {
    views.renderPane()
    const canvas = el('canvas')
    if (canvas) canvas.scrollTop = 0
    el('mod-detail-back')?.focus({ preventScroll: true })
  }
  if (cached && !force) return
  try {
    const detail = await invoke<ModDetail>('fetch_mod_detail', { page })
    if (id !== state.modDetailRequest || state.modDetailPage !== page) return
    state.modDetails.set(page, detail)
    state.modDetailError = undefined
  } catch (error) {
    if (id !== state.modDetailRequest || state.modDetailPage !== page) return
    state.modDetailError = errorText(error)
  } finally {
    if (id === state.modDetailRequest && state.modDetailPage === page) {
      state.modDetailLoading = false
      if (state.tab === 'Mods') views.renderPane()
    }
  }
}

async function installModPaths(paths: string[]): Promise<void> {
  if (!paths.length) return
  if (modsLocked()) {
    state.modInstallError = t('Stop the current operation before changing mods.')
    setNotice(state.modInstallError, true)
    if (state.tab === 'Mods') views.renderPane()
    return
  }
  state.modInstallError = undefined
  state.modInstalling = true
  try {
    await changeMods(async () => {
      try {
        const result = await invoke<InstallResult>('install_mods', { config: state.config, paths })
        setNotice(t('Installed {0}.', result.installed.join(', ')))
      } catch (error) {
        state.modInstallError = errorText(error)
        throw error
      }
    })
  } finally {
    state.modInstalling = false
    if (state.tab === 'Mods') views.renderPane()
  }
}

async function chooseAndInstallMods(): Promise<void> {
  if (modsLocked()) { views.renderPane(); return }
  const selected = await open({
    multiple: true,
    filters: [{ name: t('Mod files'), extensions: ['dll', 'asi', 'zip', 'luau'] }],
  })
  const paths = Array.isArray(selected) ? selected : selected ? [selected] : []
  if (paths.length) await installModPaths(paths)
}

// Images are fetched through the Rust proxy (no direct remote requests from
// the webview) and cached in memory and on disk by the backend.
const imageQueue: string[] = []
const imageQueued = new Set<string>()
let activeImages = 0
const MAX_IMAGE_LOADS = 3
const MAX_IMAGE_ATTEMPTS = 3
const IMAGE_RETRY_DELAYS = [350, 800]
let imageObserver: IntersectionObserver | undefined

function wait(ms: number): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, ms))
}

async function loadModImage(url: string): Promise<void> {
  for (let attempt = 1; attempt <= MAX_IMAGE_ATTEMPTS; attempt++) {
    try {
      const data = await invoke<string>('fetch_mod_image', { url })
      if (typeof data === 'string' && data.startsWith('data:image/') && data.includes(';base64,')) {
        state.modImages.set(url, { status: 'ready', data })
        return
      }
    } catch {
      // Retry transient network or cache failures below.
    }
    if (attempt < MAX_IMAGE_ATTEMPTS) await wait(IMAGE_RETRY_DELAYS[attempt - 1] ?? 800)
  }
  state.modImages.set(url, { status: 'error' })
}

function pumpImageQueue(): void {
  while (activeImages < MAX_IMAGE_LOADS && imageQueue.length) {
    const url = imageQueue.shift()!
    imageQueued.delete(url)
    activeImages++
    void loadModImage(url).finally(() => {
      activeImages--
      applyModImage(url)
      pumpImageQueue()
    })
  }
}

function requestModImage(url: string): void {
  if (imageQueued.has(url)) return
  const existing = state.modImages.get(url)
  if (existing?.status === 'ready' || existing?.status === 'error' || existing?.status === 'loading') return
  state.modImages.set(url, { status: 'loading' })
  imageQueued.add(url)
  imageQueue.push(url)
  pumpImageQueue()
}

function applyModImage(url: string): void {
  if (typeof document === 'undefined') return
  const entry = state.modImages.get(url)
  for (const img of document.querySelectorAll<HTMLImageElement>('img[data-mod-image]')) {
    if (img.dataset.modImage !== url) continue
    const frame = img.closest<HTMLElement>('.mod-image')
    if (entry?.status === 'ready' && entry.data) {
      img.src = entry.data
      img.classList.add('is-loaded')
      frame?.classList.add('is-loaded')
      frame?.classList.remove('is-error')
    } else if (entry?.status === 'error') {
      img.classList.add('is-error')
      frame?.classList.add('is-error')
    }
  }
}

function hydrateModImages(): void {
  if (typeof document === 'undefined') return
  imageObserver?.disconnect()
  imageObserver = undefined
  const pending = [...document.querySelectorAll<HTMLImageElement>('img[data-mod-image]')]
  const start = (url: string) => {
    const entry = state.modImages.get(url)
    if (entry?.status === 'ready' || entry?.status === 'error') {
      applyModImage(url)
      return
    }
    requestModImage(url)
  }
  if (typeof IntersectionObserver !== 'undefined') {
    const observer = new IntersectionObserver(entries => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue
        const url = (entry.target as HTMLElement).dataset.modImage
        if (url) start(url)
        observer.unobserve(entry.target)
      }
    }, { rootMargin: '180px' })
    imageObserver = observer
    for (const img of pending) {
      const url = img.dataset.modImage
      if (!url) continue
      const entry = state.modImages.get(url)
      if (entry?.status === 'ready' || entry?.status === 'error') applyModImage(url)
      else observer.observe(img)
    }
  } else {
    for (const img of pending) {
      const url = img.dataset.modImage
      if (url) start(url)
    }
  }
}

function setDropOverlay(active: boolean): void {
  state.modDropActive = active
  const overlay = document.getElementById('mod-drop-overlay')
  if (overlay) overlay.hidden = !active
  document.querySelector('.mods-page')?.classList.toggle('is-dropping', active)
}

let dropListenerStarted = false

async function setupModDrop(): Promise<void> {
  if (dropListenerStarted || typeof window === 'undefined' || !isTauri()) return
  dropListenerStarted = true
  try {
    await getCurrentWebview().onDragDropEvent(event => {
      const payload = event.payload
      if (state.tab !== 'Mods' || state.modDetailPage) {
        if (state.modDropActive) setDropOverlay(false)
        return
      }
      if (payload.type === 'enter' || payload.type === 'over') {
        if (!state.modDropActive) setDropOverlay(true)
        return
      }
      if (payload.type === 'leave') {
        setDropOverlay(false)
        return
      }
      if (payload.type === 'drop') {
        setDropOverlay(false)
        if (payload.paths.length) void installModPaths(payload.paths)
      }
    })
  } catch {
    dropListenerStarted = false
  }
}

function wireModKeys(): void {
  for (const row of document.querySelectorAll<HTMLElement>('.mods-page .mod-row')) {
    row.onkeydown = event => {
      if (event.key === 'ArrowLeft' || event.key === 'ArrowRight' || event.key === 'Enter') {
        event.preventDefault()
        row.querySelector('input')?.click()
      } else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
        event.preventDefault()
        const controls = [...document.querySelectorAll<HTMLInputElement>('.mods-page [data-mod]:enabled')]
        const index = controls.indexOf(event.target as HTMLInputElement)
        controls[(index + (event.key === 'ArrowUp' ? -1 : 1) + controls.length) % controls.length]?.focus()
      }
    }
  }
}

function wireModCards(): void {
  for (const card of document.querySelectorAll<HTMLElement>('.online-mod-card[data-mod-detail]')) {
    const page = card.dataset.modDetail
    if (!page) continue
    card.onclick = event => {
      if ((event.target as Element | null)?.closest('button, a')) return
      void openModDetail(page)
    }
    card.onkeydown = event => {
      if (event.target !== card) return
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault()
        void openModDetail(page)
      }
    }
  }
}

const modsPage: Page = {
  render: renderModsPage,
  restoreFocus: true,
  mounted() {
    wireModKeys()
    wireModCards()
    wireOnlineFilters()
    ensureOnlineMods()
    hydrateModImages()
    void setupModDrop()
  },
}

async function runModAction(name: string, triggerBtn?: HTMLButtonElement): Promise<void> {
  switch (name) {
    case 'mods-refresh':
      await refreshMods()
      break
    case 'mods-open':
      await invoke('open_mods_folder', { config: state.config, kind: triggerBtn?.dataset.folder })
      break
    case 'mods-clear':
    case 'mods-browse':
      await changeMods(() => chooseModFolder(name === 'mods-clear'))
      break
    case 'mods-online-refresh':
      await refreshOnlineMods()
      break
    case 'mods-online-clear':
      clearOnlineFilters()
      break
    case 'mods-online-open': {
      const page = triggerBtn?.dataset.page
      if (page) await invoke('open_mod_page', { page })
      break
    }
    case 'mods-online-detail': {
      const page = triggerBtn?.dataset.page
      if (page) await openModDetail(page, triggerBtn?.dataset.force === '1')
      break
    }
    case 'mods-online-gallery': {
      const index = Number.parseInt(triggerBtn?.dataset.index ?? '0', 10)
      if (Number.isFinite(index) && index >= 0) {
        state.modGalleryIndex = index
        views.renderPane()
      }
      break
    }
    case 'mods-detail-back': {
      state.modDetailPage = null
      state.modDetailLoading = false
      state.modDetailError = undefined
      state.modGalleryIndex = 0
      ++state.modDetailRequest
      views.renderPane()
      const canvas = el('canvas')
      if (canvas) canvas.scrollTop = 0
      break
    }
    case 'mods-install-file':
      await chooseAndInstallMods()
      break
    case 'mods-install-dismiss':
      state.modInstallError = undefined
      views.renderPane()
      break
    case 'cache-verify': {
      state.cacheCheck = await invoke<{ ok: boolean; issues: string[] }>('verify_cache', { config: state.config })
      views.renderPane()
      break
    }
    case 'cache-repair': {
      await invoke('repair_cache', { config: state.config })
      state.cacheCheck = { ok: true, issues: [] }
      setNotice('Cache repaired. Restart the game to rebuild.')
      views.renderPane()
      break
    }
  }
}

export { changeMods, modsPage, refreshMods, runModAction, setMod, setupModDrop }
