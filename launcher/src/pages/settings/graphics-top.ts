import type { ConfigFit } from '../../budget'
import { graphicsPresets, matchesPreset, presetHistory } from '../../graphics-presets'
import { t } from '../../i18n'
import { compactGpuName, displayChoice, el, formatChoiceLabel, formatSliderReadout, replaceContent, settingValue, tx } from '../../render'
import { state } from '../../state'
import { esc } from '../../ui'
import { renderFitHint } from '../../vram-fit'
import { settingCopy } from './copy'

const customHint = 'Your own mix of the settings below.'

function verdict(fit: ConfigFit, preset?: string): string {
  if (!fit.budget_gb) return t('Quality preset')
  const gpu = compactGpuName(state.hardware?.gpu)
  if (fit.verdict === 'over') {
    return preset ? t('{0} needs more VRAM than your {1} has', preset, gpu) : t('Your mix needs more VRAM than your {0} has', gpu)
  }
  // Compute advice also makes the verdict tight, without any shortage of memory.
  if (fit.reasons.some(reason => !reason.params.length)) {
    return preset ? t('{0} only just fits your {1}', preset, gpu) : t('Your mix only just fits your {0}', gpu)
  }
  return preset ? t('{0} fits your {1}', preset, gpu) : t('Your mix fits your {0}', gpu)
}

function presetArt(id: string): string {
  const common = 'viewBox="0 0 48 48" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"'
  switch (id) {
    case 'tuned':
      return `<svg ${common}><circle cx="24" cy="24" r="13"/><path d="M17.5 24.5l4.5 4.5 9-9"/></svg>`
    case 'max-fps':
      return `<svg ${common}><path d="M8 14h18M8 24h14M8 34h10"/><path d="M30 16l8 8-8 8"/><path d="M22 16l8 8-8 8" opacity=".55"/></svg>`
    case 'performance':
      return `<svg ${common}><path d="M10 34a14 14 0 1 1 28 0"/><path d="M24 34l7-7"/><circle cx="24" cy="34" r="1.8" fill="currentColor" stroke="none"/></svg>`
    case 'balanced':
      return `<svg ${common}><path d="M24 10v28"/><path d="M12 18h24"/><circle cx="16" cy="18" r="2.5"/><circle cx="32" cy="30" r="2.5"/><path d="M12 30h24"/></svg>`
    case 'quality':
      return `<svg ${common}><rect x="10" y="12" width="28" height="24" rx="2.5"/><path d="M16 18h6M16 30h16M26 18h6" opacity=".7"/><path d="M34 12v6h6" opacity=".55"/></svg>`
    default:
      return `<svg ${common}><path d="M10 16h28M10 24h28M10 32h28"/><circle cx="19" cy="16" r="2.8"/><circle cx="30" cy="24" r="2.8"/><circle cx="22" cy="32" r="2.8"/></svg>`
  }
}

export function renderGraphicsTop(fit: ConfigFit): string {
  const presets = graphicsPresets()
  const current = presets.find(matchesPreset)
  const history = presetHistory(current?.id)
  const entry = current ?? presets.find(item => item.id === history?.id) ?? presets.find(item => item.id === 'balanced')!
  const pending = state.hardwarePending || !state.settingsLoaded
  const hint = renderFitHint(fit) + (history?.undo && !history.undo.launch.console
    ? `<button type="button" class="btn sm" id="undo-preset" data-action="undo-preset">${tx('Undo')}</button>` : '')
  return `<div class="verdict"><p class="eyebrow">${tx('Graphics profile')}</p><h1>${esc(verdict(fit, current && t(current.label)))}</h1>${hint}</div>
    <div class="gfx-presets" role="radiogroup" aria-label="${tx('Quality preset')}">
      ${presets.map(item => `<button type="button" class="gfx-preset" role="radio" id="graphics-${item.id}"
        data-action="graphics-preset" data-profile="${item.id}" aria-checked="${item === current}"
        tabindex="${item === entry ? 0 : -1}"${pending ? ' disabled' : ''}>
        <div class="gfx-preset-icon">${presetArt(item.id)}</div>
        <div class="gfx-preset-name">${tx(item.label)}</div>
        <div class="gfx-preset-tagline">${tx(item.hint)}</div>
      </button>`).join('')}
      <span class="gfx-preset is-custom" role="radio" data-profile="custom" aria-disabled="true"
        aria-checked="${!current && !pending}">
        <div class="gfx-preset-icon">${presetArt('custom')}</div>
        <div class="gfx-preset-name">${tx('Custom')}</div>
        <div class="gfx-preset-tagline">${tx(customHint)}</div>
      </span>
    </div>`
}

/** Describe a preset, or the player's own mix, in the side panel. */
export function drawGraphicsTop(fit: ConfigFit, show: boolean): void {
  const target = document.getElementById('graphics-top')
  if (!target) return
  target.hidden = !show
  if (!show) return
  target.innerHTML = renderGraphicsTop(fit)
}

export function showPreset(id?: string): void {
  const info = el('row-info')
  if (!info) return
  const presets = graphicsPresets()
  const preset = id === 'custom' ? undefined : presets.find(item => item.id === id) ?? presets.find(matchesPreset)
  document.querySelector('.setting-row.focused')?.classList.remove('focused')
  const value = (key: string) => preset?.settings[key] ?? settingValue(key)
  const textures = value('texture_detail')
  const facts: [string, string][] = [
    ['upscaler_mode', formatChoiceLabel(preset ? value('upscaler_mode') : displayChoice('upscaler_mode'))],
    ['texture_detail', formatChoiceLabel(textures === 'default' ? 'full' : textures)],
    ...['draw_scale', 'crowd_density', 'traffic_density'].map(key => [key, formatSliderReadout(key, value(key)).text] as [string, string]),
  ]
  info.dataset.preset = preset?.id ?? 'custom'
  info.innerHTML = `<h2>${tx(preset?.label ?? 'Custom')}</h2><p>${tx(preset?.hint ?? customHint)}</p>
    <dl class="costs">${facts.map(([key, text]) => `<div><dt>${tx(settingCopy[key].label)}</dt><dd>${esc(text)}</dd></div>`).join('')}</dl>`
}

export function drawArt(): void { /* replaced by SVG preset icons */ }

export function paintPresetCard(item: string): void { void item }
