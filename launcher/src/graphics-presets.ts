import { evaluateConfigFit, evaluateRamFit } from './budget'
import { outputSize } from './controls'
import { t } from './i18n'
import { flushSettingWrites, forkDefaultProfile, saveConfig } from './persistence'
import { dlssFgStackState, isNvidiaGpu, settingValue } from './render'
import { state } from './state'
import type { LaunchOptions, Values } from './types'
import { views } from './views'

export type GraphicsPreset = {
  launch: Partial<LaunchOptions>
  settings: Values
}

const profiles = [
  { id: 'max-fps', label: 'Ultra Performance', mode: 'performance', draw: '50%', density: '40%',
    sharpness: 'soft', reflections: 'on',
    hint: 'Maximum FPS with aggressive performance-focused settings.' },
  { id: 'performance', label: 'Performance', mode: 'balanced', draw: '70%', density: '50%',
    sharpness: 'sharp', reflections: 'on',
    hint: 'Smooth gameplay with good visual quality.' },
  { id: 'balanced', label: 'Balanced', mode: 'quality', draw: '80%', density: '75%',
    sharpness: 'sharp', reflections: 'on',
    hint: 'A sensible balance between performance and image quality.' },
  { id: 'quality', label: 'Cinematic', mode: 'native', draw: '100%', density: '100%',
    sharpness: 'sharp', reflections: 'on',
    hint: 'Prioritize visual quality over maximum FPS.' },
]

// Starting points for the hardware-aware preset, richest first. Each lower
// step lowers the GPU load and keeps more headroom for comfortable play.
// Only values the title accepts: an unknown choice rejects the whole save.
const tunedTiers = [
  { mode: 'quality', draw: '100%', density: '85%' },
  { mode: 'quality', draw: '90%', density: '75%' },
  { mode: 'balanced', draw: '80%', density: '65%' },
  { mode: 'balanced', draw: '70%', density: '50%' },
  { mode: 'performance', draw: '60%', density: '40%' },
  { mode: 'performance', draw: '50%', density: '25%' },
] as const
const tunedTextures = ['full', '1 level down', '2 levels down'] as const

// Adapted from recompdev/tequila v0.3.0 (49973e7, GPL-3.0) and LMB v0.6.3.
// Only the console selector owns these detail overrides.
const proDetail: Values = {
  bvh_quality: 'ultra',
  rt_directional_shadows: 'low',
  rt_lod_light_shadows: 'on',
  rt_dynamic_shadows: 'on',
  global_illumination_quality: 'high',
  reflection_quality: 'high',
  mirror_quality: 'high',
  directional_shadow_quality: 'high',
  local_shadow_quality: 'high',
  shadow_soft_shadows: 'high',
  directional_screen_space_shadow_quality: '2',
  lighting_quality: 'high',
  particle_quality: 'high',
  subsurface_scatter_quality: 'high',
  tessellation: 'high',
  texture_quality: 'high',
  volumetrics_quality: 'medium',
  water_quality: 'high',
  async_compute_enabled: 'on',
  damage_models_enabled: 'on',
  decal_quality: 'high',
  decoration_resolution_shift: '0',
  deepsurface_quality: 'high',
  fur_display_quality: 'high',
  hair_gpu_memory_budget: 'high',
  hair_simulation_quality: 'high',
  texture_streaming_quality: 'medium',
  ped_max_texture_quality: 'high',
  ped_prop_max_texture_quality: 'high',
  pom_quality: 'high',
  shadow_alpha_shadow_quality: 'high',
  shadow_alpha_tinted_shadows: 'on',
  shadow_grass_shadows: 'high',
  shadow_long_shadows: 'on',
  shadow_particle_shadows: 'on',
  tree_tessellation_enabled: 'off',
  vehicle_max_texture_quality: 'ultra',
  vehicle_hd_count: '2',
  volumetrics_lighting_quality: 'medium',
  volumetrics_raymarch_resolution_unclamped: 'on',
  water_lighting_quality: 'high',
  water_simulation_quality: 'high',
  water_surface_wave_sim_quality: 'high',
  weapon_max_texture_quality: 'medium',
  map_msaa: 'on',
  vrs_enabled: 'on',
  timecycle_quality: 'medium',
}

export function activeConsoleProfile() {
  if (state.config.launch.console !== 'series-x') return 'series-s'
  // Pro is stored as Series X plus overrides, with no separate profile ID.
  // A majority distinguishes a customized Pro from isolated Series X tweaks.
  const entries = Object.entries(proDetail)
  const matches = entries.filter(([key, value]) => settingValue(key) === value)
  return matches.length > entries.length / 2 ? 'ps5-pro' : 'series-x'
}

export function consoleProfileEdit(id: string): GraphicsPreset {
  const pro = id === 'ps5-pro'
  if (!pro && activeConsoleProfile() !== 'ps5-pro') {
    return { launch: { console: id }, settings: {} }
  }
  const nvidia = isNvidiaGpu()
  const dlss = nvidia && ['default', 'dlss'].includes(settingValue('upscaler'))
  const settings: Values = {
    ...proDetail,
    ray_reconstruction: nvidia ? 'on' : 'default',
    reflex: nvidia ? 'boost' : 'default',
  }
  if (!pro) {
    for (const [key, value] of Object.entries(settings)) {
      if (settingValue(key) !== value) delete settings[key]
      else settings[key] = key === 'reflex' && dlss ? 'on' : 'default'
    }
  }
  return { launch: { console: pro ? 'series-x' : id }, settings }
}

export function presetOverrides() {
  const pins = state.config.linux?.pins
  return (['upscaler', 'upscaler_mode', 'frame_generation'] as const).filter(key => pins?.[key])
}

export function smartFrameGeneration(enabled = true): GraphicsPreset {
  // Keep the unlocker choice: RTX 20/30 load it at launch to switch DLSS on in F10.
  if (!enabled) return { launch: {}, settings: { frame_generation: 'default' } }
  const multiplier = state.config.linux?.pins.frame_generation ?? '2x'
  const { provider, streamlineReady, mfgReady } = dlssFgStackState(multiplier, 'dlss')
  // Never trade away the player's neural rendering preference in an automatic preset.
  const unlock = provider === 'unlocker' && streamlineReady && mfgReady && settingValue('neural_rendering') !== 'on'
  const dlss = streamlineReady && (provider === 'native' || provider === 'int8' || unlock)
  return {
    launch: { useMfgUnlocker: unlock },
    settings: { frame_generator: dlss ? 'dlss' : 'fsr', frame_generation: '2x' },
  }
}

// CPU-heavy detail: crowds, traffic and draw distance cost CPU time too, so a
// small CPU caps them even when the card could show more. Every value is one
// of the title's slider choices.
function cpuDetail(logical: number): { draw?: string; density?: string } {
  if (!logical) return {}
  if (logical <= 4) return { draw: '60%', density: '25%' }
  if (logical <= 6) return { draw: '70%', density: '40%' }
  if (logical <= 8) return { draw: '80%', density: '50%' }
  if (logical <= 12) return { density: '65%' }
  return {}
}

function atMost(value: string, cap: string | undefined): string {
  if (!cap) return value
  const asked = parseInt(value, 10)
  const limit = parseInt(cap, 10)
  return Number.isFinite(limit) && asked > limit ? cap : value
}

function tunedSettings(nvidia: boolean, fg: ReturnType<typeof smartFrameGeneration>, pins: string[]): Values {
  const hw = state.hardware
  const cpu = cpuDetail(hw?.logicalCores ?? 0)
  const build = (tier: typeof tunedTiers[number], texture: string): Values => {
    const settings: Values = {
      ...fg.settings,
      upscaler: nvidia ? 'dlss' : 'fsr', upscaler_mode: tier.mode,
      texture_detail: texture, draw_scale: atMost(tier.draw, cpu.draw), lod_scale: 'default',
      full_reflections: 'on',
      crowd_density: atMost(tier.density, cpu.density), traffic_density: atMost(tier.density, cpu.density),
    }
    for (const key of pins) delete settings[key]
    return settings
  }
  if (!state.config?.launch || !hw?.vramBytes || hw.vramBytes <= 0) return build(tunedTiers[2], 'full')
  const current = { ...state.values, ...(state.pendingSettingWrites ?? {}) }
  const base = evaluateConfigFit(hw, state.config, current, state.vramObserved)
  if (!base.budget_gb) return build(tunedTiers[2], 'full')
  const [width, height] = outputSize(state.config.launch.console, state.config.launch.resolution, hw, state.config.launch.ultrawide)
    .split('x').map(Number)
  const pixels = width > 0 && height > 0 ? width * height : 1920 * 1080
  // Hardware capacity relative to 1080p: budget per output pixel. This keeps
  // higher resolutions and smaller cards from being pushed to their limits.
  const ratio = base.budget_gb / (pixels / 2073600)
  const rank = ratio >= 13 ? 0 : ratio >= 8 ? 1 : ratio >= 5.5 ? 2 : ratio >= 4 ? 3 : ratio >= 2.5 ? 4 : 5
  const comfortable = (settings: Values) => {
    const values = { ...current, ...settings }
    const vram = evaluateConfigFit(hw, state.config, values, state.vramObserved)
    if (vram.budget_gb <= 0 || vram.verdict !== 'fits') return false
    if (vram.budget_gb - vram.estimated_gb < Math.max(vram.budget_gb * 0.1, 0.35)) return false
    const ram = evaluateRamFit(hw, state.config, values)
    return !ram || ram.verdict !== 'over'
  }
  const best = (withoutFrameGen: boolean): Values | undefined => {
    for (let tier = rank; tier < tunedTiers.length; tier++) {
      for (const texture of tunedTextures) {
        const settings = build(tunedTiers[tier], texture)
        if (withoutFrameGen && !pins.includes('frame_generation')) settings.frame_generation = 'off'
        if (comfortable(settings)) return settings
      }
    }
  }
  // A card too small for the lightest quality tier keeps frame generation off
  // rather than going over its budget.
  return best(false) ?? best(true) ?? build(tunedTiers[tunedTiers.length - 1], '2 levels down')
}

export function graphicsPresets() {
  const nvidia = isNvidiaGpu()
  const fg = smartFrameGeneration()
  const pins = presetOverrides()
  const tuned = {
    id: 'tuned', label: 'Tuned', hint: 'Best quality for your PC without pushing it to the limit.',
    launch: fg.launch, settings: tunedSettings(nvidia, fg, pins),
  }
  return [tuned, ...profiles.map(profile => {
    const settings: Values = {
      ...fg.settings,
      upscaler: nvidia ? 'dlss' : 'fsr', upscaler_mode: profile.mode,
      texture_detail: profile.id === 'max-fps' ? '1 level down' : 'full',
      texture_sharpness: profile.sharpness, full_reflections: profile.reflections,
      draw_scale: profile.draw, lod_scale: 'default',
      crowd_density: profile.density, traffic_density: profile.density,
    }
    for (const key of pins) delete settings[key]
    return { ...profile, launch: fg.launch, settings }
  })]
}

// VRAM tiers: one click per card size. Each caps the launch memory budgets
// (card, stream pool, kept mips, DirectStorage cache) and pairs them with
// settings the fit model in budget.ts keeps inside that card. The 6 GB tier
// also drops the extras a small card pays most for: Series X itself, Ray
// Reconstruction (slow on RTX 20/30 and a lighting risk there), Frame Warp
// and Neural Rendering. Frame generation stays at the smart 2x choice.
const vramTiers = [
  { id: 'vram-6', label: '6 GB', hint: 'For 6 GB cards (e.g. RTX 3050/4060): capped VRAM and stream budgets, lower textures, no Ray Reconstruction, Frame Warp or Neural Rendering.',
    launch: { console: 'series-s', cardBudget: 5120, streamBudget: 1536, keptMipsMb: 128, dstorageCacheGb: 2, dlssPreset: 'K' },
    mode: 'performance', texture: '2 levels down', sharpness: 'soft', reflections: 'on', draw: '70%', density: '50%',
    extra: { ray_reconstruction: 'off', neural_rendering: 'off', frame_warp: 'off' } },
  { id: 'vram-8', label: '8 GB', hint: 'For 8 GB cards: capped budgets with headroom for frame generation, textures one level down.',
    launch: { cardBudget: 6656, streamBudget: 2560, keptMipsMb: 192, dstorageCacheGb: 4 },
    mode: 'balanced', texture: '1 level down', sharpness: 'sharp', reflections: 'on', draw: '80%', density: '65%',
    extra: {} },
  { id: 'vram-12', label: '12 GB', hint: 'For 12 GB cards: automatic VRAM budgets, full textures, quality upscaling.',
    launch: { cardBudget: null, streamBudget: null, keptMipsMb: null, dstorageCacheGb: 6 },
    mode: 'quality', texture: 'full', sharpness: 'sharp', reflections: 'on', draw: '90%', density: '75%',
    extra: {} },
  { id: 'vram-12plus', label: '12 GB+', hint: 'For 12 GB and larger cards: automatic budgets, full textures and reflections, richest draw and density.',
    launch: { cardBudget: null, streamBudget: null, keptMipsMb: null, dstorageCacheGb: null },
    mode: 'quality', texture: 'full', sharpness: 'sharp', reflections: 'on', draw: '100%', density: '85%',
    extra: {} },
] as const

export function vramPresets() {
  const nvidia = isNvidiaGpu()
  const fg = smartFrameGeneration()
  const pins = presetOverrides()
  // Generation matters as much as size. RTX 20/30 (Turing/Ampere) run the
  // transformer DLSS presets and standard Ray Reconstruction slowly, so
  // their tiers use the light K preset and INT8 acceleration instead of
  // the MFG unlocker. RTX 40/50 keep the player's choices. Non-NVIDIA
  // cards (AMD RX 6000/7000/9000, Intel Arc) never get NVIDIA-only fields.
  const arch = state.hardware?.arch ?? 'unknown'
  const legacyNvidia = nvidia && (arch === 'turing' || arch === 'ampere')
  return vramTiers.map(tier => {
    const settings: Values = {
      ...fg.settings, ...tier.extra,
      upscaler: nvidia ? 'dlss' : 'fsr', upscaler_mode: tier.mode,
      texture_detail: tier.texture, texture_sharpness: tier.sharpness,
      full_reflections: tier.reflections, draw_scale: tier.draw, lod_scale: 'default',
      crowd_density: tier.density, traffic_density: tier.density,
    }
    for (const key of pins) delete settings[key]
    const launch: Partial<LaunchOptions> = { ...fg.launch, ...tier.launch }
    if (!nvidia) {
      delete launch.dlssPreset
      delete launch.dlssInt8
    } else if (legacyNvidia) {
      launch.dlssPreset = 'K'
      if (tier.id !== 'vram-6') {
        launch.dlssInt8 = tier.id === 'vram-8' ? 'auto-performance' : 'auto-precision'
        launch.useMfgUnlocker = false
      }
    }
    return { id: tier.id, label: tier.label, hint: tier.hint, launch, settings }
  })
}

export function recommendedVramPresetId(): string | undefined {
  const bytes = state.hardware?.vramBytes
  if (!bytes || bytes <= 0) return undefined
  const gib = bytes / 2 ** 30
  return gib < 7 ? 'vram-6' : gib < 10 ? 'vram-8' : gib < 14 ? 'vram-12' : 'vram-12plus'
}

export function matchesVramPreset(preset: ReturnType<typeof vramPresets>[number]): boolean {
  if (state.hardwarePending) return false
  const launchOk = Object.entries(preset.launch).every(([key, value]) =>
    state.config.launch[key as keyof LaunchOptions] === value)
  const settingsOk = Object.entries(preset.settings).every(([key, value]) =>
    key === 'frame_generation' || key === 'frame_generator' || settingValue(key) === value)
  return launchOk && settingsOk
}

// Frame generation is independently adjustable and runtime availability can change.
export function matchesPreset({ settings }: GraphicsPreset): boolean {
  return !state.hardwarePending &&
    Object.entries(settings).every(([key, value]) =>
      key === 'frame_generation' || key === 'frame_generator' || settingValue(key) === value)
}

export function needsMoreVram(id: string): boolean {
  const bytes = state.hardware?.vramBytes
  return id === 'ps5-pro' && bytes != null && bytes > 0 && bytes < 11.5 * 2 ** 30
}

export function applyPreset({ launch, settings }: GraphicsPreset, label?: string): void {
  if (Object.keys(launch).length) {
    Object.assign(state.config.launch, launch)
    void saveConfig(Object.keys(settings).length ? undefined : label).catch(() => undefined) // saveConfig reports the error.
  }
  void applyPresetSettings(settings, label)
}

export function applyPresetSettings(settings: Values, label?: string): Promise<void> {
  const entries = Object.entries(settings).filter(([key]) => !state.definitions.get(key)?.launchOnly)
  if (!entries.length) return Promise.resolve()
  for (const [key, value] of entries) {
    state.pendingSettingWrites[key] = value
    if (value === 'default') delete state.values[key]
    else state.values[key] = value
  }
  return flushSettingWrites(label)
}

let historyEntry: { profile: string; dataDir: string; id?: string; undo?: GraphicsPreset & { applied: GraphicsPreset } } | undefined

export function clearPresetHistory(): void {
  historyEntry = undefined
}

export function presetHistory(currentId?: string) {
  if (currentId && state.settingsLoaded) {
    const { activeProfile: profile, paths: { dataDir } } = state.config
    if (historyEntry?.profile !== profile || historyEntry?.dataDir !== dataDir) {
      historyEntry = { profile, dataDir, id: currentId }
    } else historyEntry.id = currentId
  }
  if (historyEntry?.profile === state.config.activeProfile && historyEntry?.dataDir === state.config.paths.dataDir) {
    return historyEntry
  }
}

// Capture only keys owned by that action, including missing INI overrides.
export function presetUndo(edit: GraphicsPreset): GraphicsPreset {
  const launch = state.config.launch
  return {
    launch: Object.fromEntries(Object.keys(edit.launch).map(key => [key, launch[key as keyof LaunchOptions]])),
    settings: Object.fromEntries(Object.keys(edit.settings).map(key => [key, settingValue(key, 'saved')])),
  }
}

// Undo only what the action changed and the player hasn't edited since.
export function prunePresetUndo(undo: GraphicsPreset, applied: GraphicsPreset): void {
  const current = presetUndo(undo)
  for (const key of Object.keys(undo.launch) as (keyof LaunchOptions)[]) {
    if (undo.launch[key] === applied.launch[key] || current.launch[key] !== applied.launch[key]) delete undo.launch[key]
  }
  for (const key of Object.keys(undo.settings)) {
    if (undo.settings[key] === applied.settings[key] || current.settings[key] !== applied.settings[key]) delete undo.settings[key]
  }
}

export function applyWithUndo(edit: GraphicsPreset, label: string, tier?: string): void {
  if (state.hardwarePending || !state.settingsLoaded || state.editingProfile) return
  const applied = { launch: { ...edit.launch }, settings: { ...edit.settings } }
  const undo = { ...presetUndo(edit), applied }
  const id = tier ?? presetHistory()?.id ?? graphicsPresets().find(matchesPreset)?.id
  if (state.config.activeProfile === 'Default') forkDefaultProfile()
  historyEntry = { profile: state.config.activeProfile, dataDir: state.config.paths.dataDir, id, undo }
  applyPreset(edit, label)
  views.refreshSettingsViewPreservingFocus()
}

// The saved values the console row's Pro replaced, given back once when the row leaves Pro.
// Only keys still at their Pro value use them.
let beforePro: { profile: string; dataDir: string; settings: Values } | undefined

export function applyConsoleProfile(id: string): void {
  if (!['series-s', 'series-x', 'ps5-pro'].includes(id)) return
  if (state.hardwarePending || !state.settingsLoaded || state.editingProfile) return
  const edit = consoleProfileEdit(id)
  const entering = id === 'ps5-pro' && activeConsoleProfile() !== 'ps5-pro'
  const replaced = entering ? presetUndo(edit).settings : undefined
  const { activeProfile, paths: { dataDir } } = state.config
  if (id !== 'ps5-pro' && beforePro?.profile === activeProfile && beforePro.dataDir === dataDir) {
    // Only keys still at their Pro value are in the edit; edits made under Pro stay.
    for (const key of Object.keys(edit.settings)) {
      const value = beforePro.settings[key]
      if (value && value !== 'default') edit.settings[key] = value
    }
    // Once: no control returns to Pro after the row leaves it, so later values would be stale.
    beforePro = undefined
  }
  applyWithUndo(edit, t('Console profile'))
  // After the edit, which may have forked the Default profile.
  if (replaced) beforePro = { profile: state.config.activeProfile, dataDir: state.config.paths.dataDir, settings: replaced }
}

// One click back to the defaults for this PC: every title setting and the
// memory/DLSS launch options go to their defaults, then the recommended
// VRAM tier for the detected card is applied on top. Undo restores all of it.
export function specsReset(): GraphicsPreset {
  const tier = vramPresets().find(item => item.id === recommendedVramPresetId())
  const pins: string[] = presetOverrides()
  const settings: Values = {}
  for (const [key, def] of state.definitions.entries()) {
    if (!pins.includes(key) && !def.launchOnly) settings[key] = 'default'
  }
  if (tier) Object.assign(settings, tier.settings)
  const launch: Partial<LaunchOptions> = {
    cardBudget: null, streamBudget: null, keptMipsMb: null, dstorageCacheGb: null,
    dlssPreset: 'default', dlssInt8: 'off', useMfgUnlocker: false,
  }
  if (tier) Object.assign(launch, tier.launch)
  return { launch, settings }
}

export function applySpecsReset(): void {
  applyWithUndo(specsReset(), t('Reset for my PC'), 'vram-reset')
}

export function applyGraphicsPreset(id: string): void {
  const preset = graphicsPresets().find(item => item.id === id) ?? vramPresets().find(item => item.id === id)
  if (preset) applyWithUndo(preset, t(preset.label), id)
}

export function undoGraphicsPreset(): void {
  const entry = presetHistory()
  if (!entry?.undo || state.editingProfile) return
  prunePresetUndo(entry.undo, entry.undo.applied)
  for (const key of presetOverrides()) delete entry.undo.settings[key]
  applyPreset(entry.undo, t('Undo'))
  entry.undo = undefined
  views.refreshSettingsViewPreservingFocus()
}

export function experimentalOverrides(): string[] {
  // A Pro profile can have extra overrides. Keep its curated detail intact.
  const pro = activeConsoleProfile() === 'ps5-pro'
  return [...state.definitions.values()]
    .filter(({ advanced, key }) => advanced && settingValue(key) !== 'default' && !(pro && settingValue(key) === proDetail[key]))
    .map(def => def.key)
}

export function resetExperimental(): void {
  const settings = Object.fromEntries(experimentalOverrides().map(key => [key, 'default']))
  applyPreset({ launch: {}, settings }, t('Reset'))
  views.refreshSettingsViewPreservingFocus()
}
