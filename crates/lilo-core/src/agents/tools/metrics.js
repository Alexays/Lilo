// An engine ignores a type it lacks instead of failing: it would read as none happened.
const supported = PerformanceObserver.supportedEntryTypes ?? []
const observed = type => !supported.includes(type) ? Promise.resolve(null) : new Promise(resolve => {
  try {
    const entries = []
    const observer = new PerformanceObserver(list => entries.push(...list.getEntries()))
    observer.observe({ type, buffered: true })
    setTimeout(() => { observer.disconnect(); resolve(entries) }, 50)
  } catch { resolve(null) }
})
const types = ['largest-contentful-paint', 'layout-shift', 'longtask']
const [lcp, shifts, longTasks] = await Promise.all(types.map(observed))
const navigation = performance.getEntriesByType('navigation')[0]
return {
  navigation: navigation ? {
    responseStartMs: Math.round(navigation.responseStart), domContentLoadedMs: Math.round(navigation.domContentLoadedEventEnd),
    loadMs: Math.round(navigation.loadEventEnd), transferBytes: navigation.transferSize
  } : null,
  paintMs: Object.fromEntries(performance.getEntriesByType('paint').map(e => [e.name, Math.round(e.startTime)])),
  largestContentfulPaintMs: lcp?.length ? Math.round(lcp.at(-1).startTime) : null,
  cumulativeLayoutShift: shifts ? Math.round(shifts.filter(e => !e.hadRecentInput).reduce((sum, e) => sum + e.value, 0) * 1000) / 1000 : null,
  longTasks: longTasks ? { count: longTasks.length, totalMs: Math.round(longTasks.reduce((sum, e) => sum + e.duration, 0)) } : null,
  // A bare null reads as a failed measure: the reply says which entries the engine never reports.
  entryTypesUnsupported: types.filter(type => !supported.includes(type)),
  domNodes: document.getElementsByTagName('*').length,
  visibility: document.visibilityState,
  resources: performance.getEntriesByType('resource').length,
  // The browser keeps 250 by default: a full buffer undercounts.
  resourceTimingFull: performance.getEntriesByType('resource').length >= 250
}
