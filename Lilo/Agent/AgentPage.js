// Page reading for agents, run in Lilo's "lilo-agent" content world: page scripts cannot see or
// tamper with it. Elements get refs ("ref_N") that stay the same for the life of the document; a
// frame's refs carry its own prefix ("fxxxxx_ref_N"), so Lilo knows which frame to ask.
(() => {
  if (window.__liloAgent) return
  const prefix = window === window.top ? '' : 'f' + Math.random().toString(36).slice(2, 8) + '_'
  const refOf = new WeakMap()
  const elementOf = new Map()
  let nextRef = 1

  const ref = el => {
    let id = refOf.get(el)
    if (!id) {
      id = prefix + 'ref_' + nextRef++
      refOf.set(el, id)
      elementOf.set(id, new WeakRef(el))
    }
    return id
  }
  const element = id => {
    const el = elementOf.get(id)?.deref()
    if (!el || !el.isConnected) throw new Error(`Element ${id} not found: read the page again`)
    return el
  }

  const implicitRoles = {
    A: el => el.hasAttribute('href') ? 'link' : null,
    BUTTON: () => 'button', SELECT: el => el.multiple ? 'listbox' : 'combobox', TEXTAREA: () => 'textbox',
    IMG: () => 'img', NAV: () => 'navigation', MAIN: () => 'main', HEADER: () => 'banner', FOOTER: () => 'contentinfo',
    ASIDE: () => 'complementary', FORM: () => 'form', DIALOG: () => 'dialog', UL: () => 'list', OL: () => 'list',
    LI: () => 'listitem', TABLE: () => 'table', TR: () => 'row', TD: () => 'cell', TH: () => 'columnheader',
    H1: () => 'heading', H2: () => 'heading', H3: () => 'heading', H4: () => 'heading', H5: () => 'heading', H6: () => 'heading',
    SUMMARY: () => 'button', LABEL: () => 'label', P: () => 'paragraph', SECTION: () => 'region', ARTICLE: () => 'article',
    OPTION: () => 'option', IFRAME: () => 'iframe', VIDEO: () => 'video', AUDIO: () => 'audio'
  }
  const inputRoles = {
    button: 'button', submit: 'button', reset: 'button', image: 'button', checkbox: 'checkbox', radio: 'radio',
    range: 'slider', number: 'spinbutton', search: 'searchbox', file: 'button', hidden: null
  }
  const role = el => {
    const explicit = el.getAttribute('role')
    if (explicit) return explicit.split(' ')[0]
    if (el.tagName === 'INPUT') return el.type in inputRoles ? inputRoles[el.type] : 'textbox'
    if (el.isContentEditable && !el.parentElement?.isContentEditable) return 'textbox'
    return implicitRoles[el.tagName]?.(el) ?? null
  }
  const interactive = el => {
    const r = role(el)
    return ['link', 'button', 'textbox', 'searchbox', 'checkbox', 'radio', 'combobox', 'listbox', 'slider', 'spinbutton',
      'switch', 'tab', 'menuitem', 'option'].includes(r) || el.hasAttribute('onclick') || el.tabIndex >= 0 && el.tagName !== 'BODY' && r !== null
  }
  const nameFromContent = new Set(['button', 'link', 'heading', 'option', 'cell', 'columnheader', 'tab', 'menuitem', 'label',
    'listitem', 'checkbox', 'radio', 'switch', 'treeitem', 'tooltip'])
  // Controls whose name says all they hold. Any other interactive element, like an app root that takes focus
  // (role=group), still has its controls listed.
  const leafRoles = new Set([...nameFromContent, 'textbox', 'searchbox', 'combobox', 'listbox', 'slider', 'spinbutton'])
  // Icon fonts (SF Symbols and the like) draw their glyphs from private-use code points: odd characters as text.
  const privateUse = /[\uE000-\uF8FF\u{F0000}-\u{FFFFD}\u{100000}-\u{10FFFD}]/gu
  const clip = (text, max = 100) => {
    const flat = (text || '').replace(privateUse, '').replace(/\s+/g, ' ').trim()
    return flat.length > max ? flat.slice(0, max) + '...' : flat
  }
  const name = el => {
    const labelled = el.getAttribute('aria-labelledby')
    if (labelled) return clip(labelled.split(' ').map(id => el.ownerDocument.getElementById(id)?.innerText ?? '').join(' '))
    const direct = el.getAttribute('aria-label') || el.getAttribute('alt') || el.getAttribute('title')
    if (direct) return clip(direct)
    // Stitch has no `labels` yet: the label wrapping the control, or naming its id.
    const labels = el.labels ?? (el.matches('button, input, meter, output, progress, select, textarea')
      ? [el.closest('label'), ...(el.id ? el.ownerDocument.querySelectorAll(`label[for="${CSS.escape(el.id)}"]`) : [])].filter(Boolean)
      : [])
    if (labels.length) return clip([...new Set(labels)].map(l => l.innerText).join(' '))
    if (el.placeholder) return clip(el.placeholder)
    // Landmarks and containers are named by their label only: their text shows as their children.
    if (!nameFromContent.has(role(el))) return ''
    return clip(el.innerText ?? el.textContent)
  }
  // An empty box that clips its content, like a collapsed menu: nothing inside shows.
  const clipped = el => {
    const box = el.getBoundingClientRect()
    if (box.width && box.height) return false
    const style = getComputedStyle(el)
    return !box.width && style.overflowX !== 'visible' || !box.height && style.overflowY !== 'visible'
  }
  // The element itself: read_page stops at the first hidden one, so its tree leaves out what they hold.
  const visible = el =>
    el.getAttribute('aria-hidden') !== 'true' && el.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true }) && !clipped(el)
  // find meets elements one by one: an ancestor hides them as well. checkVisibility covers its display and visibility.
  const shown = el => {
    if (!visible(el) || el.parentElement?.closest('[aria-hidden="true"]')) return false
    for (let ancestor = el.parentElement; ancestor; ancestor = ancestor.parentElement) if (clipped(ancestor)) return false
    return true
  }
  // A password shown as text keeps its autocomplete token.
  const secret = el => el.type === 'password' || /\b(current-password|new-password|one-time-code|cc-number|cc-csc)\b/.test(el.autocomplete)
  const details = el => {
    const parts = []
    if (el.tagName === 'A' && el.href) parts.push(`href="${clip(el.getAttribute('href'), 200)}"`)
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT') {
      if (el.type && el.tagName === 'INPUT') parts.push(`type="${el.type}"`)
      if (el.type === 'checkbox' || el.type === 'radio') parts.push(el.checked ? 'checked' : 'unchecked')
      else if (el.value) parts.push(secret(el) ? 'value=[redacted]' : `value="${clip(el.value, 200)}"`)
    }
    if (el.disabled) parts.push('disabled')
    if (/^H[1-6]$/.test(el.tagName)) parts.push(`level=${el.tagName[1]}`)
    return parts.length ? ' ' + parts.join(' ') : ''
  }

  const readPage = ({ filter = 'all', refId, depth = 15, maxChars = 50000, viewport = false } = {}) => {
    const root = refId ? element(refId) : document.body
    const lines = []
    let size = 0
    let truncated = false
    const emit = (level, text) => {
      if (truncated) return
      const line = '  '.repeat(level) + '- ' + text
      if (size + line.length > maxChars) { truncated = true; return }
      lines.push(line)
      size += line.length + 1
    }
    // viewport keeps what shows on or within 100 px of the screen's edge, each line with its box.
    const margin = 100
    const walk = (el, level) => {
      if (truncated || level > depth || !visible(el)) return
      const r = role(el)
      const isInteractive = interactive(el)
      const box = viewport ? el.getBoundingClientRect() : null
      const near = !box || box.left < innerWidth + margin && box.right > -margin && box.top < innerHeight + margin && box.bottom > -margin
      const shown = near && (filter === 'interactive' ? isInteractive : r !== null || isInteractive)
      if (shown) {
        const at = box ? ` box="${Math.round(box.x)},${Math.round(box.y)},${Math.round(box.width)},${Math.round(box.height)}"` : ''
        emit(filter === 'interactive' ? 0 : level, `${r ?? 'generic'} "${name(el)}" [${ref(el)}]${details(el)}${at}`)
      }
      if (isInteractive && filter === 'interactive' && leafRoles.has(r)) return
      const childLevel = shown ? level + 1 : level
      for (const node of (el.shadowRoot ?? el).childNodes) {
        if (node.nodeType === Node.ELEMENT_NODE) walk(node, childLevel)
        else if (node.nodeType === Node.TEXT_NODE && filter === 'all' && near && !isInteractive && !(r === 'heading' || r === 'link')) {
          const text = clip(node.textContent, 200)
          if (text) emit(childLevel, `text "${text}"`)
        }
      }
    }
    walk(root, 0)
    if (prefix && !lines.length) return ''
    const header = `${prefix ? 'Frame' : 'Page'}: ${document.title}\nURL: ${clip(location.href, 200)}\nViewport: ${innerWidth}x${innerHeight}, scrolled to ${Math.round(scrollX)},${Math.round(scrollY)}\n`
    return header + lines.join('\n') + (truncated ? `\n[Output truncated at ${maxChars} characters: pass a refId to read one part, or a smaller depth]` : '')
  }

  // The page's interactive structure as of the last snapshot(), diffed by delta() after an action so
  // its reply can say what it added, removed or changed, instead of a full read_page. Nothing watches
  // the page between the two calls.
  let structure = null
  let structureText = ''
  const ariaStates = ['aria-checked', 'aria-pressed', 'aria-expanded', 'aria-selected']
  const structureEntry = el => {
    const r = role(el) ?? 'generic'
    const label = name(el)
    const detail = details(el)
    const states = ariaStates.map(attr => el.getAttribute(attr)).filter(Boolean).join(' ')
    const editable = el.isContentEditable ? clip(el.textContent, 120) : ''
    const id = ref(el)
    return [id, { el, label, line: `${r} "${label}" [${id}]${detail}`, sig: `${r}|${label}|${detail}|${states}|${editable}` }]
  }
  // Every element read_page lists under filter "all", in document order, into open shadow roots.
  const collectStructure = (map, depth = 15) => {
    const walk = (el, level) => {
      if (level > depth || !visible(el)) return
      const mapped = role(el) !== null || interactive(el)
      if (mapped) {
        const [id, entry] = structureEntry(el)
        map.set(id, entry)
      }
      const childLevel = mapped ? level + 1 : level
      for (const node of (el.shadowRoot ?? el).childNodes)
        if (node.nodeType === Node.ELEMENT_NODE) walk(node, childLevel)
    }
    if (document.body) walk(document.body, 0)
  }
  const snapshot = () => {
    structure = new Map()
    collectStructure(structure)
    structureText = document.body?.innerText ?? ''
  }
  // The DOM held still for `quietMs`, or `maxMs` passed: what an action set off (a debounced filter, a
  // menu's animation) lands within a blink. The observer ends with the wait; nothing runs at idle.
  const quiet = (quietMs = 120, maxMs = 800) => new Promise(resolve => {
    let idle, cap
    const finish = () => { observer.disconnect(); clearTimeout(idle); clearTimeout(cap); resolve() }
    const observer = new MutationObserver(() => { clearTimeout(idle); idle = setTimeout(finish, quietMs) })
    idle = setTimeout(finish, quietMs)
    cap = setTimeout(finish, maxMs)
    observer.observe(document, { subtree: true, childList: true, attributes: true, characterData: true })
  })
  // What changed since snapshot(), as +/- /~ lines. '' when nothing did; a document replaced meanwhile
  // (the action navigated) has no baseline and says so.
  const delta = async () => {
    const before = structure
    if (!before) {
      snapshot()
      return 'The page was replaced since the action began: read_page for the new page'
    }
    const wasText = structureText
    await quiet()
    const current = new Map()
    collectStructure(current)
    const text = document.body?.innerText ?? ''
    structure = current
    structureText = text
    // The element's own text when the line does not already say it: what a status or result shows.
    const snippet = entry => {
      const shown = clip(entry.el.innerText ?? entry.el.textContent, 80)
      return shown && shown.toLowerCase() !== entry.label.toLowerCase() ? ` "${shown}"` : ''
    }
    // [mark, old entry or null, new entry or null]: formatted after the cap, so snippets cost only shown lines.
    const changes = []
    let added = 0, removed = 0, changed = 0
    for (const [id, entry] of current) {
      const old = before.get(id)
      if (!old) { added++; changes.push(['+', null, entry]) }
      else if (old.sig !== entry.sig) { changed++; changes.push(['~', old, entry]) }
    }
    for (const [id, entry] of before) if (!current.has(id)) { removed++; changes.push(['-', entry, null]) }
    const textChanged = text !== wasText
    if (!added && !removed && !changed) return textChanged ? 'Page text changed: read_page or get_page_text for it' : ''
    const header = `Page changes: +${added} added, -${removed} removed, ~${changed} changed` + (textChanged ? ', text changed' : '')
    const shown = changes.slice(0, 30).map(([mark, old, entry]) => {
      if (mark === '+') return `+ ${entry.line}${snippet(entry)}`
      if (mark === '-') return `- ${entry.line}`
      return old.line === entry.line
        ? `~ ${entry.line} (state changed)${snippet(entry)}`
        : `~ ${old.line} => ${entry.line}${snippet(entry)}`
    })
    if (changes.length > shown.length) shown.push(`... and ${changes.length - shown.length} more: read_page for the full page`)
    return header + '\n' + shown.join('\n')
  }

  // Into open shadow roots, as read_page goes: web components hold many pickers and menus.
  const elements = function* (root) {
    for (const el of root.querySelectorAll('*')) {
      yield el
      if (el.shadowRoot) yield* elements(el.shadowRoot)
    }
  }

  const controls = 'a[href], button, input, select, textarea, summary, label, [onclick], [contenteditable], ' +
    '[role=button], [role=link], [role=menuitem], [role=tab], [role=checkbox], [role=radio], [role=switch], [role=option], [role=textbox]'
  const ownText = el => [...el.childNodes].filter(node => node.nodeType === Node.TEXT_NODE).map(node => node.textContent).join(' ').trim()
  // What an element is to a user, as read_page names it: the control it belongs to when there is one. Another
  // element shows its own text only, not all a container holds.
  const describe = el => {
    if (!el) return 'nothing'
    const control = el.closest(controls)
    const target = control ?? el
    const label = name(target) || clip(control ? control.innerText ?? '' : ownText(el), 60)
    return `${role(target) ?? target.tagName.toLowerCase()}${label ? ` "${label}"` : ''}`
  }

  const find = ({ query, limit = 20 }) => {
    const needle = String(query ?? '').toLowerCase()
    const matches = []
    for (const el of document.body ? elements(document.body) : []) {
      if (matches.length >= limit) break
      const r = role(el)
      if (r === null && !interactive(el)) continue
      const line = `${r ?? 'generic'} "${name(el)}"`
      if (!(line + details(el)).toLowerCase().includes(needle) || !shown(el)) continue
      matches.push(`${line} [${ref(el)}]${details(el)}`)
    }
    if (matches.length) return matches
    // Text a user sees that no named element holds, like a web component's placeholder: the control showing it.
    const seen = new Set()
    for (const el of document.body ? elements(document.body) : []) {
      if (matches.length >= limit) break
      const label = ownText(el) || el.getAttribute('placeholder') || ''
      if (!label.toLowerCase().includes(needle) || !shown(el)) continue
      const target = el.closest(controls) ?? el
      if (seen.has(target)) continue
      seen.add(target)
      matches.push(`${role(target) ?? 'generic'} "${clip(label)}" [${ref(target)}]${details(target)}`)
    }
    return matches
  }

  // What a recorded flow stores instead of `ref`: the element's role and name as read_page gives them, its
  // ordinal among the shown elements sharing both, and whether its value is a secret (password, card,
  // one-time code) which a flow never stores.
  const locate = ({ ref: id }) => {
    const el = element(id)
    const r = role(el) ?? 'generic'
    const n = name(el)
    let nth = 0
    for (const other of document.body ? elements(document.body) : []) {
      if (other === el) break
      if ((role(other) ?? 'generic') === r && name(other) === n && shown(other)) nth++
    }
    return { role: r, name: n, nth, sensitive: credential(el) }
  }

  // The focused element, into open shadow roots and the frames this world reaches; another origin's frame stays itself.
  const focusedElement = () => {
    let el = document.activeElement
    for (let inner = el?.shadowRoot?.activeElement ?? el?.contentDocument?.activeElement; inner; inner = el.shadowRoot?.activeElement ?? el.contentDocument?.activeElement) {
      el = inner
    }
    return el
  }

  // Whether keys sent now would land in a secret field. Another origin's frame is out of reach: counted as one.
  const focusedSecret = () => {
    const el = focusedElement()
    return ['IFRAME', 'FRAME'].includes(el?.tagName) || !!el && credential(el)
  }

  // A recorded step's locator back to a live ref: the nth shown element with exactly that role and name,
  // into open shadow roots. A miss, or an element whose name changed since the recording, throws: replay
  // never picks a near match.
  const resolveTarget = ({ role: wanted, name: wantedName = '', nth = 0 }) => {
    let seen = 0
    for (const el of document.body ? elements(document.body) : []) {
      if ((role(el) ?? 'generic') !== wanted || name(el) !== wantedName || !shown(el)) continue
      if (seen++ === nth) return { ref: ref(el) }
    }
    throw new Error(`no ${wanted} "${clip(wantedName, 60)}" shows: the page no longer matches the recording`)
  }

  // What a click at (x, y) lands on, into open shadow roots.
  const hitAt = ({ x, y }) => {
    let el = document.elementFromPoint(x, y)
    for (let inner = el?.shadowRoot?.elementFromPoint(x, y); inner && inner !== el; inner = el.shadowRoot?.elementFromPoint(x, y)) el = inner
    return describe(el)
  }

  const untyped = new Set(['button', 'submit', 'reset', 'image', 'checkbox', 'radio', 'range', 'file', 'hidden', 'color'])
  // The text field keys would land in; null when none has focus and they would go to the page, its shortcuts included.
  const focusedField = () => {
    const el = focusedElement()
    if (['IFRAME', 'FRAME'].includes(el?.tagName)) return { inFrame: true }
    const typed = el?.tagName === 'TEXTAREA' || el?.tagName === 'INPUT' && !untyped.has(el.type) || el?.isContentEditable ||
      ['textbox', 'searchbox', 'combobox'].includes(el?.getAttribute('role'))
    return typed ? describe(el) : null
  }

  // Checked now, then after the DOM changes, at most every 100 ms: what was seen, or null once the time is up.
  // A timer coalesces the changes rather than a frame: frames stop in a hidden tab.
  const waitFor = ({ text: wanted, selector, role: wantedRole, name: wantedName = '', state = 'visible', timeoutMs = 10000 }) => new Promise(resolve => {
    const started = Date.now()
    const needle = String(wanted).toLowerCase()
    const nameNeedle = wantedName.toLowerCase()
    let pending = null
    const observer = new MutationObserver(() => { pending ??= setTimeout(check, 100) })
    const watched = new WeakSet()
    const watch = root => {
      if (watched.has(root)) return
      watched.add(root)
      observer.observe(root, { subtree: true, childList: true, characterData: true, attributes: true })
    }
    // innerText leaves out open shadow roots: their children are read, and their changes watched, as well.
    const shows = () => {
      let found = (document.body?.innerText ?? '').toLowerCase().includes(needle)
      for (const el of document.body ? elements(document.body) : []) {
        if (!el.shadowRoot) continue
        watch(el.shadowRoot)
        found ||= [...el.shadowRoot.children].some(child => (child.innerText ?? '').toLowerCase().includes(needle))
      }
      return found
    }
    // The first shown element read_page gives that role and name, into open shadow roots.
    const named = () => {
      for (const el of document.body ? elements(document.body) : []) {
        if (el.shadowRoot) watch(el.shadowRoot)
        if (role(el) === wantedRole && name(el).toLowerCase().includes(nameNeedle) && shown(el)) return el
      }
    }
    const finish = result => {
      observer.disconnect()
      clearTimeout(timer)
      clearTimeout(pending)
      resolve(result)
    }
    const check = () => {
      pending = null
      let seen = null
      if (selector || wantedRole) {
        const el = selector ? [...document.querySelectorAll(selector)].find(shown) : named()
        if (state === 'hidden') seen = el ? null : `${selector ?? (wantedName ? `${wantedRole} "${wantedName}"` : wantedRole)} is gone`
        else if (el && (state !== 'enabled' || !el.disabled && el.getAttribute('aria-disabled') !== 'true')) {
          seen = `${describe(el)} [${ref(el)}] is ${state === 'enabled' ? 'enabled' : 'shown'}`
        }
      } else {
        const showing = shows()
        if (showing !== (state === 'hidden')) seen = `"${wanted}" ${showing ? 'shows' : 'is gone'}`
      }
      if (seen) finish(`${seen} after ${Date.now() - started} ms`)
    }
    watch(document)
    const timer = setTimeout(() => finish(null), timeoutMs)
    check()
  })

  const text = ({ maxChars = 50000 } = {}) => {
    const root = document.querySelector('article') ?? document.querySelector('main') ?? document.body
    const body = (root?.innerText ?? '').replace(privateUse, '').trim()
    return `Title: ${document.title}\nURL: ${clip(location.href, 200)}\n\n` +
      (body.length > maxChars ? body.slice(0, maxChars) + `\n[Output truncated at ${maxChars} characters]` : body)
  }

  const setValue = ({ ref: id, value }) => {
    const el = element(id)
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' })
    el.focus?.()
    let wanted = String(value)
    if (el.tagName === 'SELECT') {
      const option = [...el.options].find(o => o.value === String(value) || o.text.trim() === String(value))
      if (!option) throw new Error(`No option "${value}" in ${id}: options are ${[...el.options].map(o => o.text.trim()).join(', ')}`)
      el.value = wanted = option.value
    } else if (el.type === 'checkbox' || el.type === 'radio') {
      el.checked = wanted = value === true || value === 'true'
    } else if (el.isContentEditable) {
      el.textContent = wanted
    } else if ('value' in el) {
      // The prototype setter, so frameworks that wrap the value property (React) see the change.
      const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype
      Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, wanted)
    } else {
      throw new Error(`${id} is not a form field`)
    }
    el.dispatchEvent(new Event('input', { bubbles: true }))
    el.dispatchEvent(new Event('change', { bubbles: true }))
    // Read after the events: the page's own handlers may have reformatted, cut or reverted the value.
    const held = el.type === 'checkbox' || el.type === 'radio' ? el.checked : el.isContentEditable ? el.textContent : el.value
    if (secret(el)) {
      return held === wanted ? `Set ${id}: it holds the value given` : `Warning: ${id} does not hold the value given: the page changed or rejected it`
    }
    return held === wanted
      ? `Set ${id} to ${JSON.stringify(held)}`
      : `Warning: ${id} holds ${JSON.stringify(held)}, not ${JSON.stringify(wanted)}: the page changed or rejected the value`
  }

  const rect = ({ ref: id, scroll = true }) => {
    const el = element(id)
    // An element already under its own center stays where the agent's last screenshot showed it. One a
    // scrolled container crops, or something covers, is in the window yet not what a click there hits.
    const reachable = box => {
      const x = box.left + box.width / 2, y = box.top + box.height / 2
      const hit = x >= 0 && y >= 0 && x < innerWidth && y < innerHeight && el.getRootNode().elementFromPoint(x, y)
      return !!hit && (hit === el || el.contains(hit))
    }
    if (scroll && !reachable(el.getBoundingClientRect())) el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' })
    const box = el.getBoundingClientRect()
    const x = box.left + box.width / 2, y = box.top + box.height / 2
    // Reported rather than clicked: a click at the wrong place would still read as done.
    if (!box.width || !box.height || !el.checkVisibility()) throw new Error(`${id} is hidden: read the page again`)
    if (scroll && !reachable(box)) {
      const cover = el.getRootNode().elementFromPoint(x, y)
      const label = cover ? cover.tagName.toLowerCase() + (cover.id ? '#' + cover.id : '') + [...cover.classList].slice(0, 3).map(c => '.' + c).join('') : 'nothing'
      throw new Error(`${id} is covered by ${label} at (${Math.round(x)}, ${Math.round(y)}): close it, or click by coordinate`)
    }
    return { x, y, width: box.width, height: box.height }
  }

  // The element a wheel at (x, y) would scroll, or the document.
  const scroller = ({ x, y }) => {
    for (let el = document.elementFromPoint(x, y); el && el !== document.documentElement; el = el.parentElement) {
      const style = getComputedStyle(el)
      if (/(auto|scroll)/.test(style.overflowY + style.overflowX) && (el.scrollHeight > el.clientHeight || el.scrollWidth > el.clientWidth)) return el
    }
    return document.scrollingElement ?? document.documentElement
  }
  const scrollState = point => { const el = scroller(point); return `${el.scrollLeft},${el.scrollTop}` }
  const scrollBy = ({ x, y, dx, dy }) => { scroller({ x, y }).scrollBy(dx, dy); return scrollState({ x, y }) }

  // A file input takes the files as the user picking them would; a label or a button wrapping one stands for it.
  const dropFile = ({ ref: id, x, y, files, input }) => {
    const transfer = new DataTransfer()
    for (const { name, type, base64 } of files) {
      transfer.items.add(new File([Uint8Array.from(atob(base64), c => c.charCodeAt(0))], name, { type }))
    }
    const names = files.map(file => file.name).join(', ')
    let target = id ? element(id) : document.elementFromPoint(x, y)
    if (!target) throw new Error('No element at that point')
    const isFileInput = el => el?.tagName === 'INPUT' && el.type === 'file'
    if (input && !isFileInput(target)) target = [target.control, target.closest('label')?.control, target.querySelector('input[type=file]')].find(isFileInput)
    if (input && !target) throw new Error('The element holds no file input: pass the ref of an <input type=file>')
    if (isFileInput(target)) {
      target.files = transfer.files
      target.dispatchEvent(new Event('input', { bubbles: true }))
      target.dispatchEvent(new Event('change', { bubbles: true }))
      return `Uploaded ${names}`
    }
    for (const type of ['dragenter', 'dragover', 'drop']) {
      target.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: transfer }))
    }
    return `Dropped ${names}`
  }

  // In a frame, coordinates are the frame's own and not the tab's: its elements get DOM events instead
  // of real clicks. click() keeps what a click activates (links, checkboxes, submit buttons).
  const act = ({ ref: id, action, modifiers = '' }) => {
    const el = element(id)
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' })
    if (action === 'scroll_to') return `Scrolled ${id} into view`
    const box = el.getBoundingClientRect()
    const keys = String(modifiers).toLowerCase().split('+')
    const base = {
      bubbles: true, cancelable: true, composed: true, view: window, clientX: box.left + box.width / 2, clientY: box.top + box.height / 2,
      ctrlKey: keys.includes('ctrl'), shiftKey: keys.includes('shift'), altKey: keys.includes('alt'), metaKey: keys.includes('cmd') || keys.includes('meta')
    }
    const fire = (Type, type, extra = {}) => el.dispatchEvent(new Type(type, { ...base, pointerType: 'mouse', isPrimary: true, ...extra }))
    fire(PointerEvent, 'pointerover')
    fire(MouseEvent, 'mouseover')
    fire(PointerEvent, 'pointermove')
    fire(MouseEvent, 'mousemove')
    if (action === 'hover') return `Hovered ${id}`
    const right = action === 'right_click'
    const button = right ? 2 : 0
    const clicks = { double_click: 2, triple_click: 3 }[action] ?? 1
    for (let detail = 1; detail <= clicks; detail++) {
      fire(PointerEvent, 'pointerdown', { button, buttons: right ? 2 : 1, detail })
      fire(MouseEvent, 'mousedown', { button, buttons: right ? 2 : 1, detail })
      if (detail === 1) el.focus?.()
      fire(PointerEvent, 'pointerup', { button, detail })
      fire(MouseEvent, 'mouseup', { button, detail })
      if (right) fire(MouseEvent, 'contextmenu', { button, detail })
      else el.click()
    }
    if (clicks === 2) fire(MouseEvent, 'dblclick', { detail: 2 })
    return `${right ? 'Right-clicked' : 'Clicked'} ${describe(el)} [${id}] in its frame`
  }

  // fetch() from this content world goes out as the page's own request: its origin, its CORS rules and
  // its profile's cookies. The body is read up to maxBytes only, so a huge response costs nothing past it.
  const request = async ({ url, method = 'GET', headers = {}, body, credentials = 'same-origin', responseType = 'text', maxBytes }) => {
    let response
    try {
      response = await fetch(url, { method, headers, body, credentials })
    } catch (e) {
      // An error must not carry the credentials the agent passed.
      let message = String(e?.message ?? e)
      for (const [key, value] of Object.entries(headers)) {
        if (/^(cookie|authorization)$/i.test(key) && value) message = message.replaceAll(String(value), '[redacted]')
      }
      throw new Error(`${method} ${url} failed: ${message} (a cross-origin request needs the server's CORS headers, as for the page)`)
    }
    const chunks = []
    let size = 0
    let truncated = false
    const reader = response.body?.getReader()
    while (reader) {
      const { done, value } = await reader.read()
      if (done) break
      if (size + value.length > maxBytes) {
        chunks.push(value.subarray(0, maxBytes - size))
        size = maxBytes
        truncated = true
        reader.cancel()
        break
      }
      chunks.push(value)
      size += value.length
    }
    const bytes = new Uint8Array(size)
    let offset = 0
    for (const chunk of chunks) { bytes.set(chunk, offset); offset += chunk.length }
    let result
    if (responseType === 'base64') {
      let binary = ''
      for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
      result = btoa(binary)
    } else {
      result = new TextDecoder().decode(bytes)
      if (responseType === 'json' && !truncated) try { result = JSON.parse(result) } catch {}
    }
    const shown = {}
    for (const [key, value] of response.headers) if (!/^(set-cookie2?|authorization|proxy-authorization)$/i.test(key)) shown[key] = value
    return { status: response.status, statusText: response.statusText, url: response.url, redirected: response.redirected, headers: shown, bytes: size, truncated, body: result }
  }

  // The fallback when a control's form says nothing: verbs matched as whole words (any script), once lowercased
  // and stripped of accents. "order" is a noun on most pages ("Save order", "Order history"), so it asks only as
  // the whole label or in a phrase that places one.
  const words = list => new RegExp(`(?<!\\p{L})(?:${list.join('|').normalize('NFD').replace(/\p{M}/gu, '')})(?!\\p{L})`, 'u')
  // Signing in, paying, buying, deleting and publishing ask every agent, whatever it may do unasked elsewhere.
  const sensitiveWords = words([
    'sign ?in|log ?in|pay|payment|buy|purchase|checkout|delete|transfer|publish|post|tweet|reply|subscribe|donate',
    '(?:place|confirm|complete|submit)(?: your| the| my)? order|order now',
    'se connecter|connexion|payer|paiement|acheter|commander|supprimer|virement|transferer|publier|poster|repondre|souscrire',
    'iniciar sesion|entrar|accedi|pagar|comprar|eliminar|borrar|excluir|publicar|paga|pagare|acquista|acquistare|elimina|eliminare|pubblica',
    'anmelden|einloggen|inloggen|zaloguj|giriş yap|bezahlen|kaufen|löschen|betalen|kopen|verwijderen|zapłać|kup|usuń|satın al',
    'войти|увійти|оплатить|купить|удалить|сплатити|купити|видалити'
  ])
  // Sending a message or signing up asks by default only.
  const ordinaryWords = words([
    'send|sign ?up|register|envoyer|inscription|inscrire|enviar|invia|inviare|senden|absenden|verzenden|wyślij|gönder',
    'отправить|надіслати'
  ])
  // Scripts written without spaces: no word boundary to match.
  const sensitiveGlyphs = /登录|登入|ログイン|로그인|支付|付款|购买|購買|购物|删除|刪除|提交订单|提交訂單|購入|削除|支払|결제|구매|삭제/
  const ordinaryGlyphs = /发送|發送|送信|전송/
  // Fields a form holds only to sign in or to pay: submitting it authenticates, or charges.
  const credential = el => secret(el) || /\bcc-[a-z-]+/.test(el.autocomplete)
  // A control submits its form when it is a submit button, or the form itself stands for Enter in a field.
  const submitsForm = el =>
    el.tagName === 'FORM' ? el
      : el.form && (el.matches('input[type=submit], input[type=image]') || el.tagName === 'BUTTON' && !/^(button|reset)$/.test(el.type)) ? el.form
        : null
  // The form sends data to another origin with a method that is not GET: it hands the data to a third party.
  const leavesOrigin = (control, form) => {
    const attr = key => control !== form && control.getAttribute(key)
    const method = (attr('formmethod') || form.getAttribute('method') || 'get').toLowerCase()
    if (method === 'get' || method === 'dialog') return false
    try { return new URL(attr('formaction') || form.getAttribute('action') || '', document.baseURI).origin !== location.origin } catch { return false }
  }
  // The label of the control a click on `ref` or at (x, y), or Enter in the focused field, would trigger, when it
  // submits a form that signs in or pays or sends data to another origin, or says it signs in, pays, buys, deletes,
  // publishes, sends or signs up, with whether that is `sensitive`; null otherwise. The form decides first: a label
  // can be an icon, or in any language.
  const consequential = ({ ref: id, x, y, enter }) => {
    const controls = 'button, a[href], input[type=submit], input[type=button], input[type=image], [role=button], [role=link], [role=menuitem]'
    const focused = focusedElement()
    const frameLabel = frame => {
      let host = ''
      try { host = new URL(frame.src, location.href).host } catch {}
      return { label: clip(frame.title) || host || frame.tagName.toLowerCase(), sensitive: true }
    }
    // Enter in another origin's frame does what that page decides, unknown here: the user decides.
    if (enter && ['IFRAME', 'FRAME'].includes(focused?.tagName)) return frameLabel(focused)
    let start = enter ? focused : id ? element(id) : document.elementFromPoint(x, y)
    // A click on a frame lands on what the frame shows there (a click by ref, at its center): the point follows
    // into each frame's own viewport, past its border and padding.
    if (!enter && ['IFRAME', 'FRAME'].includes(start?.tagName)) {
      const center = start.getBoundingClientRect()
      let [px, py] = id ? [center.left + center.width / 2, center.top + center.height / 2] : [x, y]
      while (['IFRAME', 'FRAME'].includes(start?.tagName)) {
        const box = start.getBoundingClientRect()
        const style = getComputedStyle(start)
        px -= box.left + start.clientLeft + parseFloat(style.paddingLeft)
        py -= box.top + start.clientTop + parseFloat(style.paddingTop)
        // Another origin's document is out of reach: what the click does there is unknown, so the user decides.
        if (!start.contentDocument) return frameLabel(start)
        start = start.contentDocument.elementFromPoint(px, py)
      }
    }
    // Enter in a form's text field submits it: its submit button, else the form itself, says what that does.
    const target = start?.closest(controls) ?? (enter && focused?.tagName === 'INPUT' && focused.form
      ? focused.form.querySelector('button:not([type]), button[type=submit], input[type=submit], input[type=image]') ?? focused.form
      : null)
    if (!target) return null
    const label = name(target) || clip(target.value)
    const form = submitsForm(target)
    const action = (target.form ?? target).getAttribute?.('action') ?? ''
    const said = `${label} ${action}`.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
    const sensitive = !!form && ([...form.elements].some(credential) || leavesOrigin(target, form))
      || sensitiveWords.test(said) || sensitiveGlyphs.test(said) || label.trim().toLowerCase() === 'order'
    return sensitive || ordinaryWords.test(said) || ordinaryGlyphs.test(said) ? { label: label || clip(action) || location.host, sensitive } : null
  }

  // Screenshots. A requestAnimationFrame never fires in a page that is not painted: the timeout keeps it from hanging.
  const painted = () => new Promise(resolve => {
    const done = () => resolve()
    requestAnimationFrame(() => requestAnimationFrame(done))
    setTimeout(done, 100)
  })
  const target = ({ ref: id, selector }) => {
    if (id) return element(id)
    const el = document.querySelector(selector)
    if (!el) throw new Error(`No element matches ${selector}`)
    return el
  }
  const instantScroll = (x, y) => scrollTo({ left: x, top: y, behavior: 'instant' })
  // Readies the page for a capture: lazy content loads as the range scrolls by, then images and fonts finish.
  // Returns the scroll position to put back, or null when the page stays scrolled to the element, as a click leaves it.
  const captureScroll = async ({ ref: id, selector, fullPage, maxHeight }) => {
    const el = fullPage ? null : target({ ref: id, selector })
    const start = { x: scrollX, y: scrollY }
    const box = el?.getBoundingClientRect()
    if (box && (!box.width || !box.height || !el.checkVisibility())) throw new Error(`${id ?? selector} is hidden: read the page again`)
    const fits = box && box.width <= innerWidth && box.height <= innerHeight
    if (fits) {
      if (box.top < 0 || box.left < 0 || box.bottom > innerHeight || box.right > innerWidth) {
        el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' })
        await painted()
      }
    } else {
      const from = el ? box.top + scrollY : 0
      const height = () => el ? el.getBoundingClientRect().height : document.documentElement.scrollHeight
      // Bounded in time too: an endless feed keeps growing as it scrolls.
      const deadline = Date.now() + 10000
      for (let y = from; y < from + Math.min(height(), maxHeight) && Date.now() < deadline; y += innerHeight) {
        instantScroll(scrollX, y)
        await painted()
      }
      instantScroll(0, 0)
      await painted()
    }
    const root = el ?? document
    // Shown ones only, above the cut: an image the scroll never reached does not load, and would hold the wait.
    const images = [...root.querySelectorAll('img')].filter(img => {
      const r = img.getBoundingClientRect()
      return r.width && r.height && (el || r.top < maxHeight)
    })
    await Promise.race([
      Promise.all([document.fonts.ready, ...images.map(img => img.decode().catch(() => {}))]),
      new Promise(resolve => setTimeout(resolve, 5000))
    ])
    return fits ? null : start
  }
  // The capture's box in document CSS pixels, and where the viewport is.
  const captureBox = ({ ref: id, selector, fullPage }) => {
    const root = document.documentElement
    const page = { width: Math.max(root.scrollWidth, innerWidth), height: Math.max(root.scrollHeight, document.body?.scrollHeight ?? 0) }
    const viewport = { scrollX, scrollY, innerWidth, innerHeight, pageWidth: page.width, pageHeight: page.height }
    // The client width leaves out a scrollbar, which a full-page capture does not draw.
    if (fullPage) return { x: 0, y: 0, width: root.clientWidth || innerWidth, height: page.height, ...viewport }
    const box = target({ ref: id, selector }).getBoundingClientRect()
    return { x: box.left + scrollX, y: box.top + scrollY, width: box.width, height: box.height, ...viewport }
  }
  const captureRestore = ({ x, y }) => instantScroll(x, y)
  // The page's next frame paces synthetic input at the screen's rate; the timeout covers a page that is not painted.
  const frame = () => new Promise(done => { requestAnimationFrame(() => done()); setTimeout(done, 100) })

  window.__liloAgent = {
    prefix: () => prefix, readPage, find, hitAt, focusedField, waitFor, text, setValue, rect, scrollState, scrollBy, dropFile, act, locate, resolveTarget, focusedSecret,
    request, consequential, captureScroll, captureBox, captureRestore, snapshot, delta, frame
  }
})()
