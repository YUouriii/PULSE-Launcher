// Pure sanitizer for remote mod descriptions. The backend already strips
// unsafe markup; this second pass keeps the renderer safe even if a response
// or cached payload is altered or predates the backend sanitizer.

const ALLOWED_TAGS = new Set([
  'p', 'br', 'strong', 'b', 'em', 'i', 'u', 's', 'del', 'code', 'pre',
  'h2', 'h3', 'h4', 'h5', 'ul', 'ol', 'li', 'blockquote', 'hr', 'a',
])
const VOID_TAGS = new Set(['br', 'hr'])
const MAX_HTML_CHARS = 120_000

const HTML_ESCAPES: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
}

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, ch => HTML_ESCAPES[ch]!)
}

// Remote descriptions arrive HTML-escaped; decode the common/numeric entities
// first so re-escaping shows the author's text instead of literal entities.
function escapeText(value: string): string {
  return escapeHtml(decodeModEntities(value))
}

function decodeEntity(entity: string): string | null {
  switch (entity) {
    case 'amp': return '&'
    case 'lt': return '<'
    case 'gt': return '>'
    case 'quot': return '"'
    case 'apos':
    case '#39': return "'"
    case 'nbsp': return ' '
    default: {
      let code: number | null = null
      if (/^#x[0-9a-f]+$/i.test(entity)) code = Number.parseInt(entity.slice(2), 16)
      else if (/^#[0-9]+$/.test(entity)) code = Number.parseInt(entity.slice(1), 10)
      if (code == null || !Number.isFinite(code) || code <= 0 || code > 0x10ffff) return null
      try {
        return String.fromCodePoint(code)
      } catch {
        return null
      }
    }
  }
}

export function decodeModEntities(value: string): string {
  let out = ''
  let rest = value
  while (true) {
    const start = rest.indexOf('&')
    if (start < 0) {
      out += rest
      break
    }
    out += rest.slice(0, start)
    const candidate = rest.slice(start + 1)
    const end = candidate.indexOf(';')
    const entity = end > 0 && end <= 12 ? candidate.slice(0, end) : ''
    const decoded = entity ? decodeEntity(entity) : null
    if (decoded != null) {
      out += decoded
      rest = candidate.slice(end + 1)
    } else {
      out += '&'
      rest = candidate
    }
  }
  return out
}

export function safeExternalHref(raw: string): string | null {
  const decoded = decodeModEntities(raw).trim()
  if (!decoded || decoded.length > 2048) return null
  if (/[\u0000-\u001f\u007f\s]/.test(decoded)) return null
  try {
    const url = new URL(decoded)
    if (url.protocol !== 'http:' && url.protocol !== 'https:') return null
    if (!url.hostname || url.username || url.password) return null
    return url.href
  } catch {
    return null
  }
}

function findTagEnd(input: string, start: number): number {
  let quote: string | null = null
  for (let i = start; i < input.length; i++) {
    const ch = input[i]
    if (quote) {
      if (ch === quote) quote = null
    } else if (ch === '"' || ch === "'") {
      quote = ch
    } else if (ch === '>') {
      return i
    }
  }
  return -1
}

function parseAttrs(input: string): Record<string, string> {
  const attrs: Record<string, string> = {}
  let i = 0
  while (i < input.length) {
    while (i < input.length && (/[\s/]/.test(input[i]))) i++
    if (i >= input.length) break
    const nameStart = i
    while (i < input.length && !/[\s=/]/.test(input[i])) i++
    if (i === nameStart) {
      i++
      continue
    }
    const name = input.slice(nameStart, i).toLowerCase()
    while (i < input.length && /\s/.test(input[i])) i++
    let value = ''
    if (input[i] === '=') {
      i++
      while (i < input.length && /\s/.test(input[i])) i++
      if (input[i] === '"' || input[i] === "'") {
        const quote = input[i]
        i++
        const start = i
        while (i < input.length && input[i] !== quote) i++
        value = input.slice(start, i)
        if (input[i] === quote) i++
      } else {
        const start = i
        while (i < input.length && !/\s/.test(input[i])) i++
        value = input.slice(start, i)
      }
    }
    if (!(name in attrs)) attrs[name] = value
  }
  return attrs
}

function cleanTitle(raw: string): string {
  return decodeModEntities(raw)
    .replace(/[\u0000-\u001f\u007f]/g, '')
    .trim()
    .slice(0, 200)
}

export function sanitizeModHtml(input: unknown): string {
  const source = String(input ?? '').slice(0, MAX_HTML_CHARS)
  const out: string[] = []
  const stack: string[] = []
  let cursor = 0
  while (cursor < source.length) {
    const start = source.indexOf('<', cursor)
    if (start < 0) {
      out.push(escapeText(source.slice(cursor)))
      break
    }
    out.push(escapeText(source.slice(cursor, start)))
    const next = source[start + 1] ?? ''
    if (!/[A-Za-z/!?]/.test(next)) {
      out.push('&lt;')
      cursor = start + 1
      continue
    }
    if (source.startsWith('<!--', start)) {
      const end = source.indexOf('-->', start + 4)
      cursor = end < 0 ? source.length : end + 3
      continue
    }
    const end = findTagEnd(source, start + 1)
    if (end < 0) {
      out.push(escapeText(source.slice(start)))
      break
    }
    const content = source.slice(start + 1, end).trim()
    cursor = end + 1
    if (!content || content.startsWith('!') || content.startsWith('?')) continue
    if (content.startsWith('/')) {
      const match = /^[A-Za-z0-9]*/.exec(content.slice(1).trimStart())
      const tag = (match?.[0] ?? '').toLowerCase()
      if (!ALLOWED_TAGS.has(tag) || VOID_TAGS.has(tag)) continue
      const position = stack.lastIndexOf(tag)
      if (position >= 0) {
        while (stack.length > position) out.push(`</${stack.pop()}>`)
      }
      continue
    }
    const nameMatch = /^[A-Za-z0-9]+/.exec(content)
    if (!nameMatch) continue
    const tag = nameMatch[0].toLowerCase()
    if (!ALLOWED_TAGS.has(tag)) continue
    if (tag === 'br') {
      out.push('<br>')
      continue
    }
    if (tag === 'hr') {
      out.push('<hr>')
      continue
    }
    const rest = content.slice(nameMatch[0].length).trim()
    if (tag === 'a') {
      const attrs = parseAttrs(rest.replace(/\/+$/, '').trimEnd())
      const href = attrs.href ? safeExternalHref(attrs.href) : null
      if (!href) continue
      let anchor = `<a href="${escapeHtml(href)}" target="_blank" rel="noopener noreferrer nofollow"`
      if (attrs.title) {
        const title = cleanTitle(attrs.title)
        if (title) anchor += ` title="${escapeHtml(title)}"`
      }
      out.push(anchor + '>')
      stack.push('a')
      continue
    }
    out.push(`<${tag}>`)
    stack.push(tag)
  }
  while (stack.length) out.push(`</${stack.pop()}>`)
  return out.join('')
}
