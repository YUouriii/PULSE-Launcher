import assert from 'node:assert/strict'
import { registerHooks } from 'node:module'
import test from 'node:test'
import { LAUNCHER_LANGUAGES, setLanguage, t } from '../src/i18n.ts'
import { frameGenProvider, launchHook, runtimePlan, vendor, warnNeuralRendering } from '../src/runtimePlan.ts'

registerHooks({
  resolve(specifier, context, next) {
    return next(/^(\.\/locales\/|\.\/(controls|ui|i18n|mod-detail)$)/.test(specifier) ? specifier + '.ts' : specifier, context)
  },
})
const {
  formatModCategory,
  modImage,
  onlineModCategories,
  onlineModMatches,
  renderModDetail,
  renderMods,
  renderOnlineModCard,
} = await import('../src/mods.ts')
const { sanitizeModHtml } = await import('../src/mod-detail.ts')

function fixture() {
  return {
    folders: [{ path: 'mods', default: true }, { path: 'other', fromEnv: true }],
    mods: [
      { name: '<x>&.asi', enabled: true, path: 'mods/<x>&.asi', folder: 'mods', shadowed: true },
      { name: 'a.dll', enabled: true, path: 'other/a.dll', folder: 'other', conflict: true },
    ],
    warnings: ['<script>bad()</script>'],
    noMods: true,
    vise: { enabled: true, canToggle: false, pluginsDir: 'plugins', scriptsDir: 'scripts', watch: false,
      plugins: [{ name: 'vise-luau.asi', enabled: false }], scripts: [{ name: 'one.luau', enabled: true }] },
  }
}
const inputs = html => html.match(/<input[^>]*>/g) ?? []

test('Mods safely renders every language and keeps file actions tied to their original paths', async () => {
  globalThis.document = { documentElement: {} }
  for (const [language] of LAUNCHER_LANGUAGES.slice(1)) {
    await setLanguage(language)
    const html = renderMods(fixture(), 'other', false, false)
    assert.ok(html.includes(t('Native mods')))
    assert.ok(html.includes(t('Inactive')))
    assert.ok(html.includes(t('Live reload is off.')))
    assert.ok(html.includes('LARP_NO_MODS=1'))
    assert.doesNotMatch(html, /<x>|<script>/)
    assert.match(html, /&lt;x&gt;&amp;\.asi/)
    const switches = inputs(html)
    assert.equal(switches.length, 6)
    assert.deepEqual(switches.map(s => s.includes(' disabled')), [true, false, true, true, false, false])
    const key = switches[1].match(/data-mod="([^"]+)"/)[1]
    assert.deepEqual(JSON.parse(decodeURIComponent(key)), { kind: 'file', path: 'mods/<x>&.asi' })
  }
  await setLanguage('en')
})

test('the active headline excludes shadowed duplicates and conflicting native mods', () => {
  const list = fixture()
  list.noMods = false
  list.mods.push({ name: '<x>&.asi', enabled: true, path: 'other/<x>&.asi', folder: 'other' })
  const html = renderMods(list, 'other', false, false)
  assert.match(html, /<h1>1 of 3 mods are on<\/h1>/)
  assert.match(html, /Duplicate name/)
})

test('busy state prevents changes but leaves browsing and refresh available', () => {
  const list = fixture()
  const html = renderMods(list, 'other', false, true)
  assert.ok(inputs(html).every(input => input.includes(' disabled')))
  for (const kind of ['default', 'extra', 'plugins', 'scripts']) assert.ok(html.includes('id="mods-open-' + kind + '"'))
  assert.match(html, /data-action="mods-clear" disabled/)
  assert.match(html, /data-action="mods-browse" disabled/)
  assert.match(html, /data-action="mods-refresh">/)
  assert.match(renderMods({ ...list, vise: null, mods: [] }, '', false, false), /No native mods found/)
})

test('Mods page keeps extra panels inside its layout and shows loading and empty states', async () => {
  await setLanguage('en')
  const list = { folders: [{ path: 'mods', default: true }], mods: [], warnings: [], noMods: false, vise: null }
  const html = renderMods(list, '', false, false, {
    aside: '<section class="side-card cache-card"></section>',
    below: '<section class="mods-online"></section>',
  })
  assert.match(html, /class="mods-side"/)
  assert.match(html, /mod-empty/)
  assert.match(html, /No mods in your mods folder yet/)
  assert.ok(html.indexOf('mods-side') < html.indexOf('mods-online'))
  assert.ok(html.includes('class="side-card cache-card"'))
  const loading = renderMods(undefined, '', false, false)
  assert.match(loading, /mods-page/)
  assert.match(loading, /Loading mods/)
})

test('Mod descriptions allow safe formatting and links but strip scripts, styles and unsafe URLs', () => {
  const html = sanitizeModHtml(
    '<h3>Title</h3><p onclick="x()">a <b>b</b> &amp; 1 < 2</p>' +
    '<script>alert(1)</script><img src="x" onerror="alert(2)">' +
    '<a href="https://example.com/path?x=1&y=2" title="ok">safe</a>' +
    '<a href="javascript:alert(3)">bad</a><a href="https://user:pass@example.com">creds</a>' +
    '<a href="data:text/html,hi">data</a><!-- hidden -->'
  )
  assert.ok(html.includes('<h3>Title</h3>'))
  assert.ok(html.includes('a <b>b</b> &amp; 1 &lt; 2'))
  assert.ok(!/<script|<img|onclick|onerror|javascript:|data:text|hidden/i.test(html))
  assert.ok(html.includes('<a href="https://example.com/path?x=1&amp;y=2" target="_blank" rel="noopener noreferrer nofollow" title="ok">safe</a>'))
  assert.ok(html.includes('bad') && !html.includes('user:pass'))
  assert.equal(sanitizeModHtml('<p>unclosed'), '<p>unclosed</p>')
  assert.equal(sanitizeModHtml('<p>a <notatag> b</p>'), '<p>a  b</p>')
  assert.equal(sanitizeModHtml("<p>Tom &amp; Jerry&#39;s &lt;tag&gt;</p>"), "<p>Tom &amp; Jerry&#39;s &lt;tag&gt;</p>")
})

test('mod images never point at remote URLs directly and load only through cached data URLs', () => {
  const pending = modImage('https://api.vicemods6.com/media/media/a/b.png', '"<x>"')
  assert.ok(pending.includes('data-mod-image="https://api.vicemods6.com/media/media/a/b.png"'))
  assert.ok(!pending.includes(' src="'))
  assert.ok(pending.includes('alt="&quot;&lt;x&gt;&quot;"'))
  const loaded = modImage('https://api.vicemods6.com/media/media/a/b.png', 'art', url => ({ status: 'ready', data: 'data:image/png;base64,AAAA' }))
  assert.ok(loaded.includes('src="data:image/png;base64,AAAA"'))
  assert.ok(loaded.includes('is-loaded'))
  const failed = modImage('https://api.vicemods6.com/media/media/a/b.png', 'art', () => ({ status: 'error' }))
  assert.ok(failed.includes('is-error'))
})

test('mod detail page renders gallery, metadata, sanitized description and the external download route', async () => {
  await setLanguage('en')
  const detail = {
    id: 'a',
    name: '<b>Mod</b>',
    summary: 'Summary <img src=x onerror=alert(1)>',
    author: 'Jane <Doe>',
    version: '1.2.3',
    kind: 'script',
    sizeBytes: 2048,
    downloads: 1234,
    pagePath: 'owner/slug',
    descriptionHtml: '<p>Hello</p><script>alert(1)</script><a href="https://example.com">site</a>',
    categories: ['Gameplay'],
    tags: ['tag1'],
    license: 'MIT',
    updatedAt: '2026-01-02T03:04:05Z',
    versionsCount: 3,
    thumbnailUrl: 'https://api.vicemods6.com/media/media/a/thumb.png?w=640',
    media: [
      { url: 'https://api.vicemods6.com/media/media/a/one.png', thumbUrl: 'https://api.vicemods6.com/media/media/a/one.png?w=160', caption: 'First', width: 1280, height: 720 },
      { url: 'https://api.vicemods6.com/media/media/a/two.png', thumbUrl: null, caption: 'Second' },
    ],
    dependencies: [{ name: 'VISE', relation: 'requires' }],
    builds: ['Windows x64'],
  }
  const html = renderModDetail(detail, { galleryIndex: 1, images: url => ({ status: url.includes('two') ? 'ready' : 'loading', data: url.includes('two') ? 'data:image/png;base64,QQ==' : undefined }) })
  assert.ok(!html.includes('<b>Mod</b>') && html.includes('&lt;b&gt;Mod&lt;/b&gt;'))
  assert.ok(!html.includes('<img src=x') && html.includes('Summary &lt;img'))
  assert.ok(!html.includes('<script>'))
  assert.ok(html.includes('<a href="https://example.com/" target="_blank" rel="noopener noreferrer nofollow">site</a>'))
  assert.ok(html.includes('data-action="mods-detail-back"'))
  assert.equal(html.split('data-action="mods-online-open"').length - 1, 1)
  assert.ok(html.includes('data-action="mods-online-open" data-page="owner/slug"'))
  assert.ok(html.includes('data-action="mods-online-gallery" data-index="0"'))
  assert.ok(html.includes('2 of 2'))
  assert.ok(html.includes('Second'))
  assert.ok(html.includes('src="data:image/png;base64,QQ=="'))
  assert.ok(html.includes('1.2.3') && html.includes('Jane &lt;Doe&gt;') && html.includes('2.0 KB'))
  assert.ok(html.includes('Gameplay') && html.includes('tag1') && html.includes('MIT') && html.includes('VISE'))
  assert.ok(html.includes('Windows x64'))
  assert.ok(html.includes('Downloads happen on the mod page'))
  const empty = renderModDetail({ ...detail, media: [], descriptionHtml: '', thumbnailUrl: null, categories: [], tags: [], dependencies: [], builds: [] })
  assert.ok(!empty.includes('mod-gallery'))
  assert.ok(!empty.includes('No images for this mod.'))
  assert.ok(!empty.includes('mod-image'))
  assert.ok(empty.includes('No description provided.'))
})

test('online mod cards omit image boxes for mods without images and support category/search metadata', () => {
  const base = {
    id: 'one', name: 'Street Tools', summary: 'Handy utilities', author: 'Maker', version: '1.0',
    kind: 'Tools', sizeBytes: 1024, downloads: 12, pagePath: 'chiev/street-tools',
    categories: ['tools', 'gameplay'], source: 'chiev',
  }
  const withThumb = renderOnlineModCard({ ...base, thumbnailUrl: 'https://i.imgur.com/a.png' })
  assert.ok(withThumb.includes('online-mod-thumb'))
  assert.ok(withThumb.includes('data-mod-image="https://i.imgur.com/a.png"'))
  assert.ok(withThumb.includes('Chiev VI'))
  const noThumb = renderOnlineModCard({ ...base, id: 'two', thumbnailUrl: null })
  assert.ok(!noThumb.includes('mod-image'))
  assert.ok(!noThumb.includes('online-mod-thumb'))
  assert.ok(noThumb.includes('has-no-thumb'))
  assert.ok(noThumb.includes('data-categories="tools gameplay"'))
  assert.ok(onlineModMatches(base, 'street tools', 'tools'))
  assert.ok(onlineModMatches(base, 'chiev', 'all'))
  assert.ok(!onlineModMatches(base, 'street', 'vehicles'))
  assert.ok(!onlineModMatches(base, 'nothing', 'all'))
  assert.deepEqual(onlineModCategories([base, { ...base, id: 'three', categories: ['menus'] }]), ['menus', 'tools', 'gameplay'].sort((a, b) => formatModCategory(a).localeCompare(formatModCategory(b))))
  assert.equal(formatModCategory('menus'), 'Mod menus')
  assert.equal(formatModCategory('custom_things'), 'Custom Things')
})

test('installed mods manager shows clear On/Off state and validated install/dropzone controls', () => {
  const list = fixture()
  list.noMods = false
  const html = renderMods(list, '', false, false, { installing: false })
  assert.ok(html.includes('Installed mods'))
  assert.ok(html.includes('class="mod-state is-on">On<'))
  assert.ok(html.includes('class="mod-state is-off">Off<'))
  assert.ok(html.includes('data-action="mods-install-file"'))
  assert.ok(html.includes('Install from file'))
  assert.ok(html.includes('Drag and drop mod files here'))
  assert.ok(html.includes('id="mod-drop-overlay" hidden'))
  const busy = renderMods(list, '', false, true, { installing: true })
  assert.ok(busy.includes('Installing…'))
  assert.match(busy, /data-action="mods-install-file" disabled/)
  const dropping = renderMods(list, '', false, false, { dropActive: true, installError: '<script>bad</script>' })
  assert.ok(dropping.includes('is-dropping'))
  assert.ok(!dropping.includes('id="mod-drop-overlay" hidden'))
  assert.ok(!dropping.includes('<script>bad</script>') && dropping.includes('&lt;script&gt;bad&lt;/script&gt;'))
  assert.ok(dropping.includes('data-action="mods-install-dismiss"'))
})

test('Mods page online and cache labels are translated in every language', async () => {
  globalThis.document = { documentElement: {} }
  const keys = [
    'No mods in your mods folder yet',
    'Copy .dll or .asi files into the mods folder, or pick an extra mods folder below.',
    'Online mods',
    'Browse community mods from vicemods6.com and Chiev VI. Open a mod page to download files, then copy them into your mods folder.',
    'Loading online mods…',
    'Could not load online mods.',
    'No online mods found.',
    'Open mod page',
    'Search mods',
    'Category',
    'All categories',
    'Clear filters',
    'No mods match your filters.',
    'Downloads happen on the mod page. Open it to download files.',
    'Shader cache check',
    'Verify shader cache',
    'Verify cached shaders before playing. Repair replaces missing files.',
    'Re-check',
  ]
  for (const [language] of LAUNCHER_LANGUAGES.slice(1)) {
    if (language === 'en') continue
    await setLanguage(language)
    for (const key of keys) assert.notEqual(t(key), key, `${language} ${key}`)
  }
  await setLanguage('en')
})

const packages = ['agility', 'sdl', 'dlss', 'dlss-int8', 'dlss-rr', 'dlss-latewarp', 'streamline', 'mfg', 'fsr', 'xess']
  .map(id => ({ id, status: 'Verified' }))
const settings = { upscaler: 'default', generator: 'default', generation: 'off', int8: false, rr: 'off', unlocker: false, frameWarp: 'off' }
test('only recommend packages needed by the selected GPU and features', () => {
  const plan = (vendorId, overrides, arch) => runtimePlan(packages, { vendorId, arch }, { ...settings, ...overrides }).recommended.map(p => p.id)
  assert.deepEqual(plan(0x1002), ['agility', 'sdl', 'fsr'])
  assert.deepEqual(plan(0x1002, { upscaler: 'dlss', generator: 'dlss', generation: '2x', unlocker: true, frameWarp: 'on' }), ['agility', 'sdl', 'fsr'])
  assert.deepEqual(plan(0x8086, { upscaler: 'xess' }), ['agility', 'sdl', 'xess'])
  assert.deepEqual(plan(0x10de, { upscaler: 'off' }), ['agility', 'sdl'])
  assert.deepEqual(plan(0x10de, { rr: 'on', int8: true, frameWarp: 'on', generation: '3x', unlocker: true }, 'ada'),
    ['agility', 'sdl', 'dlss', 'dlss-int8', 'dlss-rr', 'dlss-latewarp', 'streamline', 'mfg'])
  assert.equal(vendor({ vendorId: 0x1002, gpu: 'NVIDIA' }), 'amd')
  assert.equal(vendor({ gpu: 'Intel Arc' }), 'intel')
  assert.equal(vendor(), 'unknown')
})
test('DLSS providers and openNR warnings track the selected generation path, including Auto', () => {
  for (const [arch, int8, two, multi] of [
    ['ada', false, 'native', 'unlocker'], ['rtx40', true, 'native', 'unlocker'],
    ['blackwell', false, 'native', 'native'], ['rtx50', true, 'native', 'native'],
    ['turing', false, 'unlocker', 'unlocker'], ['rtx20', true, 'int8', 'int8'],
    ['ampere', true, 'int8', 'int8'], ['rtx30', false, 'unlocker', 'unlocker'],
    ['rdna3', true, 'none', 'none'], ['unknown', false, 'none', 'none'], [undefined, true, 'none', 'none'],
  ]) {
    for (const generator of ['default', 'dlss', 'fsr', 'xess']) {
      for (const multiplier of ['off', 'default', '2x', '3x', '4x']) {
        const dlss = ['default', 'dlss'].includes(generator)
        const expected = !dlss || ['off', 'default'].includes(multiplier) ? 'none' : multiplier === '2x' ? two : multi
        const provider = frameGenProvider(arch, int8, multiplier, generator)
        const label = [arch, int8, multiplier, generator].join('/')
        assert.equal(provider, expected, label)
        for (const unlocker of [true, false]) {
          assert.equal(warnNeuralRendering(false, provider, multiplier, unlocker), false, label)
          const warning = expected === 'unlocker' && (unlocker || multiplier === '3x' || multiplier === '4x')
          assert.equal(warnNeuralRendering(true, provider, multiplier, unlocker), warning, label)
        }
      }
    }
  }
})

// The same table as dlss_fg_runtime in the launcher backend.
test('a launch loads the RTX 20/30 hook while frame generation is off or FSR generates', () => {
  const hooks = (arch, cases) => {
    for (const [multiplier, generator, neural, expected] of cases) {
      const label = [arch, multiplier, generator, neural].join('/')
      assert.equal(launchHook(arch, false, multiplier, generator, neural), expected, label)
    }
  }
  for (const arch of ['turing', 'rtx20', 'ampere', 'rtx30']) {
    hooks(arch, [
      ['off', 'default', false, 'unlocker'], ['default', 'dlss', false, 'unlocker'], ['2x', 'dlss', false, 'unlocker'],
      ['2x', 'fsr', false, 'unlocker'], ['off', 'xess', false, 'unlocker'], ['2x', 'xess', false, 'none'],
      // openNR keeps it out until DLSS frame generation is saved. Auto is DLSS here.
      ['off', 'default', true, 'none'], ['off', 'dlss', true, 'none'], ['2x', 'fsr', true, 'none'],
      ['2x', 'dlss', true, 'unlocker'], ['3x', 'default', true, 'unlocker'],
    ])
    for (const neural of [true, false]) {
      for (const multiplier of ['off', '2x']) {
        for (const generator of ['default', 'dlss', 'fsr']) {
          assert.equal(launchHook(arch, true, multiplier, generator, neural), 'int8', 'openNR does not pause with INT8')
        }
      }
      assert.equal(launchHook(arch, true, '2x', 'xess', neural), 'none')
    }
  }
  for (const arch of ['ada', 'rtx40']) {
    hooks(arch, [
      ['off', 'dlss', false, 'none'], ['2x', 'dlss', false, 'none'], ['3x', 'dlss', false, 'unlocker'],
      ['4x', 'default', true, 'unlocker'], ['4x', 'fsr', false, 'none'],
    ])
  }
  for (const arch of ['blackwell', 'rtx50', 'rdna3', undefined]) {
    for (const multiplier of ['off', '2x', '4x']) assert.equal(launchHook(arch, false, multiplier), 'none')
  }
})

test('the plan installs what a standby hook needs for the live switch in F10', () => {
  const fg = ['streamline', 'mfg', 'dlss-int8', 'xess']
  const plan = (arch, overrides, vendorId = 0x10de) => runtimePlan(packages, { vendorId, arch },
    { ...settings, upscaler: 'fsr', unlocker: true, ...overrides }).recommended.map(pkg => pkg.id).filter(id => fg.includes(id))
  for (const arch of ['turing', 'ampere']) {
    for (const generation of ['off', 'default']) {
      assert.deepEqual(plan(arch, { generation }), ['streamline', 'mfg'], generation)
      assert.deepEqual(plan(arch, { generation, unlocker: false }), [])
      assert.deepEqual(plan(arch, { generation, customUnlocker: true }), ['streamline'])
      assert.deepEqual(plan(arch, { generation, neuralRendering: true }), [])
      for (const unlocker of [true, false]) {
        assert.deepEqual(plan(arch, { generation, int8: true, neuralRendering: true, unlocker }), ['dlss-int8', 'streamline'])
      }
    }
    assert.deepEqual(plan(arch, { generation: '2x', generator: 'fsr' }), ['streamline', 'mfg'])
    assert.deepEqual(plan(arch, { generation: '2x', neuralRendering: true }), ['streamline', 'mfg'])
    // Streamline stays out of an XeSS run.
    assert.deepEqual(plan(arch, { generation: '2x', generator: 'xess' }), ['xess'])
  }
  for (const arch of ['ada', 'blackwell', 'unknown', undefined]) {
    assert.deepEqual(plan(arch, {}), [], arch)
    assert.deepEqual(plan(arch, { int8: true }), [], arch)
  }
  assert.deepEqual(plan('ampere', { int8: true }, 0x1002), [])
})

test('FG package recommendations ignore stale unlocker flags and include INT8 even with FSR upscaling', () => {
  for (const [arch, generation, int8, extra] of [
    ['ada', '2x', false, []], ['ada', '3x', false, ['mfg']], ['blackwell', '4x', false, []],
    ['ampere', '2x', true, ['dlss-int8']], ['turing', '2x', false, ['mfg']],
  ]) {
    const gpu = { arch, vendorId: 0x10de }
    const plan = runtimePlan(packages, gpu, { ...settings, upscaler: 'fsr', generation, int8, unlocker: true })
    assert.deepEqual(plan.recommended.map(pkg => pkg.id).filter(id => ['mfg', 'dlss-int8'].includes(id)), extra, arch)
  }
})

test('an installed package with a mismatched hash still needs repair', () => {
  const altered = packages.map(p => ({ ...p, status: p.id === 'fsr' ? 'Installed' : p.id === 'mfg' ? 'Missing' : p.status }))
  const plan = runtimePlan(altered, { vendorId: 0x1002 }, settings)
  assert.deepEqual(plan.pending.map(p => p.id), ['fsr'])
  assert.equal(plan.verified, 2)
})

test('DLSS frame generation alone does not install the DLSS upscaling package', () => {
  for (const upscaler of ['fsr', 'off', 'dlss', 'default']) {
    const plan = runtimePlan(packages, { arch: 'ada', vendorId: 0x10de },
      { ...settings, upscaler, generator: 'dlss', generation: '2x' })
    const ids = plan.recommended.map(pkg => pkg.id)
    assert.equal(ids.includes('streamline'), true)
    assert.equal(ids.includes('dlss'), ['dlss', 'default'].includes(upscaler))
  }
})
