/* global defineTheme */
// 系统原生主题：跟随系统强调色，侧栏与标题栏使用原生毛玻璃材质，卡片启用 Liquid Glass / 半透明表面。
defineTheme({
  apiVersion: 1,
  id: 'example.system',
  name: '系统原生',
  author: 'Clash Party 示例',
  version: '1.0.0',
  systemAccent: true,
  windowBackdrop: 'window',
  chart: 'area',
  cssVars: {
    theme: { radius: '10px' },
    light: {
      background: '#f5f5f7',
      card: '#ffffff',
      foreground: '#1d1d1f',
      primary: '#007aff',
      'muted-foreground': '#6e6e73',
      border: '#d2d2d7',
      sidebar: '#ececef',
      'chart-2': '#34c759'
    },
    dark: {
      background: '#1c1c1e',
      card: '#2c2c2e',
      foreground: '#f5f5f7',
      primary: '#0a84ff',
      'muted-foreground': '#98989d',
      border: '#38383a',
      sidebar: '#1c1c1e',
      'chart-2': '#30d158'
    }
  },
  shell({ ui, compact }) {
    /** @type {ThemeNavOptions} */
    const nav = { ring: 'none', radius: 8, hoverBg: 'tint', transitionMs: 80 }
    /** @type {ThemePage[]} */
    const pages = ['overview', 'proxies', 'profiles', 'connections', 'rules', 'traffic', 'logs']
    const sidebar = compact
      ? ui.stack(
          {
            width: 64,
            backdrop: 'sidebar',
            backdropBlending: 'behindWindow',
            bg: 'rail',
            bgAlpha: 0.42,
            align: 'center',
            padding: 8,
            gap: 4
          },
          ...pages.map((p) => ui.nav(p, 'icon', nav)),
          ui.spacer(),
          ui.nav('settings', 'icon', nav)
        )
      : ui.stack(
          {
            width: 204,
            backdrop: 'sidebar',
            backdropBlending: 'behindWindow',
            bg: 'rail',
            bgAlpha: 0.42,
            padding: 12,
            gap: 4
          },
          ...pages.map((p) => ui.nav(p, 'pill', nav)),
          ui.spacer(),
          ui.nav('settings', 'pill', nav)
        )
    const content = ui.stack({ grow: true, bg: 'canvas', bgAlpha: 0.78 }, ui.page())
    return {
      top: [
        ui.slot('brand'),
        ui.spacer(),
        ui.value('mode', 'muted', 12, false),
        ui.value('status', 'good', 13),
        ui.slot('power')
      ],
      topBackdrop: 'titlebar',
      topBgAlpha: 0.65,
      body: ui.row({ gap: 0, align: 'stretch' }, sidebar, content)
    }
  },
  nodes({ compact }) {
    return { columns: compact ? 1 : 2, fields: ['state', 'name', 'protocol'] }
  },
  dashboard({ ui, compact }) {
    const hero = ui.card(
      { glass: 'regular', bg: 'surface', bgAlpha: 0.68, padding: 16, gap: 12 },
      ui.row(
        { align: 'center', gap: 12 },
        ui.stack(
          { grow: true, gap: 2 },
          ui.value('profile', 'ink', 16, true),
          ui.value('core', 'muted', 12, false)
        ),
        ui.counter('connectionsInline'),
        ui.slot('engine')
      ),
      ui.row(ui.counter('download'), ui.counter('upload'), ui.counter('connections')),
      ui.chart('area', compact ? 100 : 150)
    )
    const controls = compact
      ? [
          ui.card({ glass: 'regular', bg: 'surface', bgAlpha: 0.68 }, ui.slot('segments')),
          ui.card({ glass: 'regular', bg: 'surface', bgAlpha: 0.68 }, ui.slot('network'))
        ]
      : [
          ui.row(
            { gap: 12, align: 'stretch' },
            ui.card(
              { grow: true, glass: 'regular', bg: 'surface', bgAlpha: 0.68 },
              ui.slot('segments')
            ),
            ui.card(
              { grow: true, glass: 'regular', bg: 'surface', bgAlpha: 0.68 },
              ui.slot('network')
            )
          )
        ]
    return [
      hero,
      ...controls,
      ui.slot('exit'),
      ui.slot('services', {
        items: ['github', 'chatgpt', 'claude', 'gemini', 'youtube', 'netflix'],
        limit: compact ? 4 : 6,
        columns: compact ? 2 : 3,
        showIp: !compact,
        showRegion: true,
        gap: 10
      })
    ]
  }
})
