// QuickJS evaluates this expression in a fresh context on explicit import.
globalThis.compileTheme = function (source) {
  'use strict'
  delete globalThis.compileTheme
  const api = {
    group:
      (type) =>
      (...items) => {
        const style = items[0]?.type || Array.isArray(items[0]) ? {} : items.shift()
        return { type, style, children: items.flat() }
      },
    plot(style) {
      if (typeof style !== 'function') return style
      const custom = []
      const pen = Object.freeze({
        line: (channel, points, width = 2, opacity = 1) => {
          custom.push({ channel, points, width, opacity })
        },
        fill: (channel, points, opacity = 0.18) => {
          custom.push({ channel, points, opacity })
        },
        samples: (baseline = 1, scale = -1) =>
          Array.from({ length: 60 }, (_, i) => [i / 59, baseline, scale])
      })
      if (style(pen) !== undefined) throw new Error('chart 请同步调用 line 或 fill，无需返回值')
      for (const path of custom) {
        path.points = path.points.map((p) => (p.length === 2 ? [...p, 0] : p))
      }
      return { custom }
    },
    responsive(render) {
      if (typeof render !== 'function') throw new Error('shell、nodes 和 dashboard 需要是函数')
      return { wide: render({ compact: false, ui }), compact: render({ compact: true, ui }) }
    }
  }
  const ui = Object.freeze({
    row: api.group('row'),
    stack: api.group('stack'),
    card: api.group('card'),
    banner: (artwork, content) => ({ type: 'banner', artwork, content }),
    counter: (key) => ({ type: 'counter', key }),
    text: (text, tone = 'ink', size = 14, bold = false) => ({
      type: 'text',
      text,
      tone,
      size,
      bold
    }),
    value: (key, tone = 'ink', size = 20, bold = true) => ({
      type: 'value',
      key,
      tone,
      size,
      bold
    }),
    metric: (key) => ({ type: 'metric', key }),
    chart: (style, height = 104, stretch = false) => ({
      type: 'chart',
      style: api.plot(style),
      height,
      stretch
    }),
    nav: (page, style = 'tab') => ({ type: 'link', page, style }),
    slot: (name) => ({ type: 'slot', name }),
    when: (condition, yes, no) => ({ type: 'when', condition, yes, no }),
    spacer: () => ({ type: 'spacer' }),
    page: () => ({ type: 'page' })
  })
  let calls = 0
  let plugin
  const stringify = JSON.stringify
  new Function('defineTheme', '"use strict";\n' + source)((spec) => {
    calls++
    plugin = spec
  })
  if (calls !== 1 || !plugin || typeof plugin !== 'object') {
    throw new Error('请调用一次 defineTheme({...})')
  }
  const { dashboard, shell, nodes, ...data } = plugin
  data.chart = api.plot(data.chart)
  if (nodes !== undefined) data.nodes = api.responsive(nodes)
  if (shell !== undefined) data.shell = api.responsive(shell)
  if (dashboard !== undefined) data.layouts = api.responsive(dashboard)
  return stringify(data)
}
