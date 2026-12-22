import { icons } from './controls'
import { t } from './i18n'
import { sanitizeModHtml } from './mod-detail'
import { esc, renderSwitch } from './ui'

type ModFile = { name: string; enabled: boolean; conflict: boolean }
type NativeMod = ModFile & { path: string; folder: string; shadowed: boolean; viaViceHook: boolean }
type Vise = {
  enabled: boolean; canToggle: boolean; pluginsDir: string; scriptsDir: string
  watch: boolean; plugins: ModFile[]; scripts: ModFile[]
}
export interface ModList {
  folders: { path: string; exists: boolean; default: boolean; fromEnv: boolean }[]
  mods: NativeMod[]
  noMods: boolean
  warnings: string[]
  vise: Vise | null
}

export interface OnlineMod {
  id: string
  name: string
  summary: string
  author: string
  version: string
  kind: string
  sizeBytes: number
  downloads: number
  pagePath: string | null
  thumbnailUrl?: string | null
  categories: string[]
  source: string
}

export interface ModMedia {
  url: string
  thumbUrl: string | null
  caption: string
  width?: number | null
  height?: number | null
}

export interface ModDependency {
  name: string
  relation: string
}

export interface ModDetail {
  id: string
  name: string
  summary: string
  author: string
  version: string
  kind: string
  sizeBytes: number
  downloads: number
  pagePath: string | null
  source?: string
  descriptionHtml: string
  categories: string[]
  tags: string[]
  license: string | null
  updatedAt: string | null
  versionsCount: number
  thumbnailUrl: string | null
  media: ModMedia[]
  dependencies: ModDependency[]
  builds: string[]
}

export interface ModImageState {
  status: 'loading' | 'ready' | 'error'
  data?: string
}

export type ModImageLookup = (url: string) => ModImageState | undefined

export interface ModPageExtras {
  aside?: string
  below?: string
  installError?: string
  images?: ModImageLookup
  dropActive?: boolean
  installing?: boolean
}

export interface ModDetailOptions {
  images?: ModImageLookup
  galleryIndex?: number
  busy?: boolean
}

// Each row is bound to the exact file shown. A rescan or reordering never
// retargets a click to another file at the same position.
export type ModChange =
  | { kind: 'native' | 'vise' }
  | { kind: 'file'; path: string }
  | { kind: 'plugin' | 'script'; name: string }

export function formatModSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return ''
  const units = ['B', 'KB', 'MB', 'GB']
  let value = bytes
  let unit = 0
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024
    unit++
  }
  return `${value >= 10 || unit === 0 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`
}

export function formatDownloads(count: number): string {
  if (!Number.isFinite(count) || count <= 0) return '0'
  try {
    return new Intl.NumberFormat(undefined, { notation: 'compact', maximumFractionDigits: 1 }).format(count)
  } catch {
    return String(count)
  }
}

export function formatModDate(value: string | null | undefined): string {
  if (!value) return ''
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return ''
  try {
    return new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric' }).format(date)
  } catch {
    return date.toISOString().slice(0, 10)
  }
}

const CATEGORY_LABELS: Record<string, string> = {
  audio: 'Audio',
  characters: 'Characters',
  environment: 'Environment',
  frameworks: 'Frameworks',
  fun: 'Fun and powers',
  gameplay: 'Gameplay',
  graphics: 'Graphics',
  hosts: 'Launchers and hosts',
  menus: 'Mod menus',
  multiplayer: 'Multiplayer',
  scripts: 'Scripts',
  tools: 'Tools',
  ui: 'UI',
  vehicles: 'Vehicles',
  visuals: 'Visuals',
  weapons: 'Weapons',
  world: 'World',
}

export function formatModCategory(category: string): string {
  const key = category.trim().toLowerCase()
  if (!key) return ''
  if (CATEGORY_LABELS[key]) return CATEGORY_LABELS[key]!
  return key.replace(/[-_]+/g, ' ').replace(/\b\p{L}/gu, ch => ch.toUpperCase())
}

export function modSourceLabel(source: string | undefined): string {
  return source === 'chiev' ? 'Chiev VI' : 'Vice Mods'
}

export function onlineModCategories(mods: OnlineMod[]): string[] {
  const categories = new Set<string>()
  for (const mod of mods) {
    for (const category of mod.categories ?? []) {
      const key = category.trim().toLowerCase()
      if (key) categories.add(key)
    }
  }
  return [...categories].sort((a, b) => formatModCategory(a).localeCompare(formatModCategory(b)))
}

export function onlineModMatches(mod: OnlineMod, search: string, category: string): boolean {
  if (category && category !== 'all') {
    if (!(mod.categories ?? []).some(item => item.trim().toLowerCase() === category.toLowerCase())) return false
  }
  const query = search.trim().toLocaleLowerCase()
  if (!query) return true
  const haystack = [
    mod.name,
    mod.author,
    mod.summary,
    mod.kind,
    ...(mod.categories ?? []).map(formatModCategory),
    modSourceLabel(mod.source),
    mod.source === 'chiev' ? 'chiev chiefos' : 'vicemods6 vice mods',
  ].join(' ').toLocaleLowerCase()
  return query.split(/\s+/).every(term => haystack.includes(term))
}

export function renderOnlineModCard(mod: OnlineMod, images?: ModImageLookup, hidden = false): string {
  const page = mod.pagePath
  const sourceLabel = modSourceLabel(mod.source)
  const meta = [mod.author, mod.version ? `v${mod.version}` : '', sourceLabel].filter(Boolean).join(' · ')
  const stats = [t('{0} downloads', formatDownloads(mod.downloads)), formatModSize(mod.sizeBytes)].filter(Boolean).join(' · ')
  const thumb = mod.thumbnailUrl ? modImage(mod.thumbnailUrl, mod.name, images, 'online-mod-thumb') : ''
  const detailAttrs = page
    ? ` data-mod-detail="${esc(page)}" role="button" tabindex="0" aria-label="${esc(t('Details') + ': ' + mod.name)}"`
    : ''
  const search = [
    mod.name,
    mod.author,
    mod.summary,
    mod.kind,
    ...(mod.categories ?? []).map(formatModCategory),
    sourceLabel,
    mod.source === 'chiev' ? 'chiev chiefos' : 'vicemods6 vice mods',
  ].join(' ').toLowerCase()
  return `<article class="online-mod-card${page ? ' is-clickable' : ''}${thumb ? '' : ' has-no-thumb'}"${detailAttrs} data-mod-id="${esc(mod.id)}" data-mod-source="${esc(mod.source)}" data-search="${esc(search)}" data-categories="${esc((mod.categories ?? []).join(' ').toLowerCase())}"${hidden ? ' hidden' : ''}>
    ${thumb}
    <div class="online-mod-head">
      <h3><bdi>${esc(mod.name)}</bdi></h3>
      ${mod.kind ? `<span class="online-mod-kind">${esc(mod.kind)}</span>` : ''}
    </div>
    ${meta ? `<p class="online-mod-meta">${esc(meta)}</p>` : ''}
    ${mod.summary ? `<p class="online-mod-summary">${esc(mod.summary)}</p>` : ''}
    <div class="online-mod-foot">
      <span class="online-mod-stats">${esc(stats)}</span>
      <div class="online-mod-actions">
        ${page ? `<button type="button" class="btn sm" data-action="mods-online-detail" data-page="${esc(page)}">${esc(t('Details'))}</button>` : ''}
        ${page ? `<button type="button" class="btn sm ghost" data-action="mods-online-open" data-page="${esc(page)}">${esc(t('Open mod page'))}</button>` : ''}
      </div>
    </div>
  </article>`
}

export function modImage(url: string, alt: string, images?: ModImageLookup, className = ''): string {
  const entry = images?.(url)
  const loaded = entry?.status === 'ready' && entry.data
  const classes = ['mod-image', className, loaded ? 'is-loaded' : '', entry?.status === 'error' ? 'is-error' : '']
    .filter(Boolean).join(' ')
  return `<span class="${classes}">
    <span class="mod-image-placeholder" aria-hidden="true">${icons.mods}</span>
    <img data-mod-image="${esc(url)}"${loaded ? ` src="${esc(entry.data)}"` : ''} alt="${esc(alt)}" loading="lazy" decoding="async" draggable="false">
  </span>`
}

function metaRow(label: string, value: string): string {
  return value ? `<div class="mod-meta-row"><dt>${esc(label)}</dt><dd><bdi>${esc(value)}</bdi></dd></div>` : ''
}

export function renderModDetail(detail: ModDetail, options: ModDetailOptions = {}) {
  const images = options.images
  const media = detail.media.filter(item => item.url)
  const galleryIndex = media.length ? Math.min(Math.max(options.galleryIndex ?? 0, 0), media.length - 1) : 0
  const stageItem = media[galleryIndex]
  const stageUrl = stageItem?.url ?? detail.thumbnailUrl ?? ''
  const stageAlt = stageItem?.caption || detail.name
  const gallery = stageUrl
    ? `<section class="mod-detail-card mod-gallery" aria-label="${esc(t('Gallery'))}">
        <div class="mod-gallery-stage">
          ${modImage(stageUrl, stageAlt, images, 'mod-gallery-main')}
          ${media.length > 1 ? `<span class="mod-gallery-count">${esc(t('{0} of {1}', galleryIndex + 1, media.length))}</span>` : ''}
          ${stageItem?.caption ? `<p class="mod-gallery-caption">${esc(stageItem.caption)}</p>` : ''}
        </div>
        ${media.length > 1 ? `<div class="mod-gallery-thumbs" role="group" aria-label="${esc(t('Gallery'))}">
          ${media.map((item, index) => `<button type="button" id="mod-gallery-${index + 1}" class="mod-gallery-thumb${index === galleryIndex ? ' is-active' : ''}" data-action="mods-online-gallery" data-index="${index}" aria-pressed="${index === galleryIndex}" aria-label="${esc(t('Image {0}', index + 1))}" title="${esc(item.caption || t('Image {0}', index + 1))}">
            ${modImage(item.thumbUrl || item.url, item.caption || t('Image {0}', index + 1), images)}
          </button>`).join('')}
        </div>` : ''}
      </section>`
    : ''

  const description = sanitizeModHtml(detail.descriptionHtml)
  const tags = detail.categories.length || detail.tags.length
    ? `<div class="mod-meta-section">
        ${detail.categories.length ? `<h3>${esc(t('Categories'))}</h3><div class="mod-chips">${detail.categories.map(item => `<span class="mod-chip">${esc(formatModCategory(item))}</span>`).join('')}</div>` : ''}
        ${detail.tags.length ? `<h3>${esc(t('Tags'))}</h3><div class="mod-chips">${detail.tags.map(item => `<span class="mod-chip is-tag">${esc(item)}</span>`).join('')}</div>` : ''}
      </div>`
    : ''
  const dependencies = detail.dependencies.length
    ? `<div class="mod-meta-section">
        <h3>${esc(t('Dependencies'))}</h3>
        <ul class="mod-dependency-list">${detail.dependencies.map(dep => `<li><bdi>${esc(dep.name)}</bdi>${dep.relation ? ` <small>${esc(dep.relation)}</small>` : ''}</li>`).join('')}</ul>
      </div>`
    : ''
  const builds = detail.builds.length
    ? `<div class="mod-meta-section">
        <h3>${esc(t('Builds'))}</h3>
        <div class="mod-chips">${detail.builds.map(build => `<span class="mod-chip is-tag">${esc(build)}</span>`).join('')}</div>
      </div>`
    : ''
  const meta = [
    metaRow(t('Author'), detail.author),
    metaRow(t('Mod version'), detail.version ? `v${detail.version}` : ''),
    metaRow(t('Size'), formatModSize(detail.sizeBytes)),
    metaRow(t('Downloads'), formatDownloads(detail.downloads)),
    metaRow(t('Updated'), formatModDate(detail.updatedAt)),
    metaRow(t('License'), detail.license ?? ''),
    metaRow(t('Versions'), detail.versionsCount > 0 ? String(detail.versionsCount) : ''),
  ].join('')
  const metaLine = [detail.author, detail.kind, detail.version ? `v${detail.version}` : '', modSourceLabel(detail.source)].filter(Boolean).join(' · ')
  return `<div class="mods-page mod-detail-page">
    <div class="page-head mod-detail-head">
      <div class="mod-detail-title">
        <button type="button" class="btn sm ghost mod-detail-back" id="mod-detail-back" data-action="mods-detail-back">${icons.chevron}<span>${esc(t('Back'))}</span></button>
        <div class="mod-detail-heading">
          <h1><bdi>${esc(detail.name)}</bdi></h1>
          ${metaLine ? `<p class="mod-detail-meta-line"><bdi>${esc(metaLine)}</bdi></p>` : ''}
        </div>
      </div>
      <div class="mod-detail-actions">
        ${detail.kind ? `<span class="online-mod-kind">${esc(detail.kind)}</span>` : ''}
      </div>
    </div>
    <div class="page-cols mod-detail-cols">
      <div class="page-main mod-detail-main">
        ${detail.summary ? `<p class="mod-detail-summary">${esc(detail.summary)}</p>` : ''}
        ${gallery}
        <section class="mod-detail-card mod-description-card">
          <h2>${esc(t('Details'))}</h2>
          ${description
            ? `<div class="mod-description">${description}</div>`
            : `<p class="mod-note">${esc(t('No description provided.'))}</p>`}
        </section>
      </div>
      <aside class="mods-side mod-detail-side">
        <section class="side-card mod-meta-card">
          <h2>${esc(t('Details'))}</h2>
          ${meta ? `<dl class="mod-meta-list">${meta}</dl>` : ''}
          ${tags}
          ${dependencies}
          ${builds}
        </section>
        ${detail.pagePath ? `<section class="side-card mod-download-card">
          <h2>${esc(t('Download'))}</h2>
          <p>${esc(t('Downloads happen on the mod page. Open it to download files.'))}</p>
          <button type="button" class="btn primary" data-action="mods-online-open" data-page="${esc(detail.pagePath)}">${icons.download}${esc(t('Open mod page'))}</button>
        </section>` : ''}
      </aside>
    </div>
  </div>`
}

export function renderMods(list: ModList | undefined, extra: string, nativeOff: boolean, busy: boolean, extras: ModPageExtras = {}) {
  const refresh = `<button type="button" class="btn" id="mods-refresh" data-action="mods-refresh">${icons.refresh}${esc(t('Refresh'))}</button>`
  if (!list) return `<div class="mods-page">
    <div class="page-head">
      <div><h1>${esc(t('Mods'))}</h1><p>${esc(t('Loading mods…'))}</p></div>
      ${refresh}
    </div>
  </div>`
  const openButton = (kind: string, label: string, style = '') =>
    `<button type="button" class="btn ${style}" data-action="mods-open" data-folder="${kind}" id="mods-open-${kind}">${icons.folder}${esc(label)}</button>`
  function folder(kind: string, path: string, title: string) {
    return `<div class="mod-folder">
      <div><strong>${esc(title)}</strong><bdi class="mod-path" dir="ltr">${esc(path)}</bdi></div>
      ${openButton(kind, t('Open folder'), 'ghost')}
    </div>`
  }
  function row(label: string, change: ModChange, checked: boolean, note = '', locked = false) {
    const key = encodeURIComponent(JSON.stringify(change))
    const path = change.kind === 'file' ? change.path : ''
    const stateLabel = t(checked ? 'On' : 'Off')
    return `<label class="mod-row"${path ? ` title="${esc(path)}"` : ''}>
      <span class="mod-row-main"><bdi>${esc(label)}</bdi>${note ? `<small>${esc(note)}</small>` : ''}</span>
      <span class="mod-row-control">
        <span class="mod-state ${checked ? 'is-on' : 'is-off'}">${esc(stateLabel)}</span>
        ${renderSwitch('mod', key, label, checked, busy || locked)}
      </span>
    </label>`
  }
  const disabled = nativeOff || list.noMods
  const paused = t('Inactive')
  const conflict = t('File conflict')
  const native = list.folders.map(dir => {
    const kind = dir.default ? 'default' : 'extra'
    const title = dir.fromEnv ? 'LARP_MODS_DIR' : dir.default ? t('Mods folder') : t('Extra mods folder')
    const files = list.mods.filter(file => file.folder === dir.path)
    // The side panel opens the default folder, so its files need no heading.
    return (dir.default ? '' : folder(kind, dir.path, title)) + files.map(file => {
      const note = file.conflict ? conflict : file.shadowed ? t('Duplicate name') : disabled ? paused : file.viaViceHook ? 'ViceHook' : ''
      return row(file.name, { kind: 'file', path: file.path }, file.enabled, note, file.conflict)
    }).join('')
  }).join('')
  const vise = list.vise
  function group(kind: 'plugin' | 'script', path: string, files: ModFile[]) {
    const title = kind === 'plugin' ? t('Plugins') : t('Scripts')
    const inactive = !vise?.enabled || (kind === 'script' &&
      !vise.plugins.some(file => file.enabled && file.name.toLowerCase() === 'vise-luau.asi'))
    return folder(kind + 's', path, title) + files.map(file =>
      row(file.name, { kind, name: file.name }, file.enabled, file.conflict ? conflict : inactive ? paused : '', file.conflict),
    ).join('')
  }
  const visePanel = vise ? `
    <section class="mod-group">
      ${row('VISE', { kind: 'vise' }, vise.enabled, vise.canToggle ? '' : t('Check the VISE installation.'), !vise.canToggle)}
      ${group('plugin', vise.pluginsDir, vise.plugins)}
      ${group('script', vise.scriptsDir, vise.scripts)}
      ${vise.scripts.length ? `<p class="mod-note">${esc(t('Scripts require vise-luau.asi.'))} ${vise.watch ? '' : esc(t('Live reload is off.'))}</p>` : ''}
    </section>` : ''
  const hasViseItems = !!vise && (vise.plugins.length > 0 || vise.scripts.length > 0)
  const defaultFolder = list.folders.find(dir => dir.default)
  const empty = `<div class="mod-empty">
    <div class="mod-empty-icon">${icons.mods}</div>
    <div class="mod-empty-body">
      <h2>${esc(t('No mods in your mods folder yet'))}</h2>
      <p>${esc(t('Copy .dll or .asi files into the mods folder, or pick an extra mods folder below.'))}</p>
      ${defaultFolder ? `<bdi class="mod-path" dir="ltr">${esc(defaultFolder.path)}</bdi>` : ''}
      ${defaultFolder ? `<div class="mod-empty-actions">
        <button type="button" class="btn sm" data-action="mods-open" data-folder="default">${icons.folder}${esc(t('Open mods folder'))}</button>
      </div>` : ''}
    </div>
  </div>`
  const on = list.mods.filter(file => file.enabled && !file.conflict && !file.shadowed).length
  const installError = extras.installError
    ? `<div class="mod-install-error" role="alert">
        <span><bdi>${esc(extras.installError)}</bdi></span>
        <button type="button" class="btn sm icon-only ghost" data-action="mods-install-dismiss" aria-label="${esc(t('Close'))}">${icons.close}</button>
      </div>`
    : ''
  return `<div class="mods-page${extras.dropActive ? ' is-dropping' : ''}">
    <div class="page-head">
      <div><h1>${esc(!list.mods.length ? t('No native mods found.') : disabled ? t('Mods are off') : t('{0} of {1} mods are on', on, list.mods.length))}</h1>
        <p>${esc(t('Changes apply the next time you play.'))}</p></div>
      ${row(t('Native mods'), { kind: 'native' }, !disabled, list.noMods ? 'LARP_NO_MODS=1' : '', list.noMods)}
    </div>
    <div class="page-cols"><div class="page-main mod-list">
    <div class="mod-manager-head">
      <h2>${esc(t('Installed mods'))}</h2>
      <p>${esc(t('Changes apply the next time you play.'))}</p>
    </div>
    ${busy ? `<p class="callout" role="status">${esc(t('Stop the current operation before changing mods.'))}</p>` : ''}
    ${list.warnings.length ? `<details class="mod-warning"><summary>${esc(t('Check your mod folders.'))}</summary>
      ${list.warnings.map(warning => `<bdi class="mod-path">${esc(warning)}</bdi>`).join('')}</details>` : ''}
    ${!list.folders.length
      ? `<p class="mod-note">${esc(t('Check the game folder and PULSE core in Settings → Launcher → Folders.'))}</p>`
      : !list.mods.length && !hasViseItems
        ? empty
        : `<section class="mod-group${disabled ? ' is-off' : ''}">
            ${native || `<p class="mod-note">${esc(t('Check the game folder and PULSE core in Settings → Launcher → Folders.'))}</p>`}
          </section>`}
    ${visePanel}
    <div class="mod-folder extra-folder">
      <div><strong>${esc(t('Extra mods folder'))}</strong>
        <p>${esc(t('Optional. Mods here load first.'))}</p>
        ${extra && !list.folders.some(f => f.path === extra) ? `<bdi class="mod-path" dir="ltr">${esc(extra)}</bdi>` : ''}
      </div>
      <div class="mod-buttons">
        ${extra ? `<button type="button" id="mods-clear" class="btn ghost" data-action="mods-clear" ${busy ? 'disabled' : ''}>${esc(t('Clear'))}</button>` : ''}
        <button type="button" id="mods-browse" class="btn" data-action="mods-browse" ${busy ? 'disabled' : ''}>${esc(t('Browse'))}</button>
      </div>
    </div>
    <div class="mod-folder"><p>${esc(t('Check Logs for mods that failed to load.'))}</p>
      <button type="button" class="btn" data-tab="Logs">${esc(t('Logs'))}</button></div>
    </div>
    <aside class="mods-side">
      <section class="side-card mod-install-card" id="mod-install-card">
        <h2>${esc(t('Add a mod'))}</h2>
        <p>${esc(t('Only add mods you trust. Copy .dll or .asi files directly into the mods folder.'))}</p>
        <div class="mod-dropzone" id="mod-dropzone">
          <span class="mod-dropzone-icon" aria-hidden="true">${icons.upload}</span>
          <strong>${esc(t('Drag and drop mod files here'))}</strong>
          <small>${esc(t('.dll, .asi, or flat .zip archives. VISE .luau scripts need VISE installed.'))}</small>
        </div>
        <div class="mod-install-actions">
          <button type="button" class="btn primary" data-action="mods-install-file" ${busy ? 'disabled' : ''}>${icons.upload}${esc(t(extras.installing ? 'Installing…' : 'Install from file'))}</button>
          ${list.folders.some(dir => dir.default) ? openButton('default', t('Open mods folder')) : ''}
          ${refresh}
        </div>
        ${installError}
      </section>
      ${extras.aside ?? ''}
    </aside></div>
    ${extras.below ?? ''}
    <div class="mod-drop-overlay" id="mod-drop-overlay"${extras.dropActive ? '' : ' hidden'}>
      <div class="mod-drop-overlay-card">
        <span class="mod-dropzone-icon" aria-hidden="true">${icons.upload}</span>
        <strong>${esc(t('Drop mod files to install'))}</strong>
        <small>${esc(t('.dll, .asi, or flat .zip archives. VISE .luau scripts need VISE installed.'))}</small>
      </div>
    </div>
  </div>`
}
