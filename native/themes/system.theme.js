/* global defineTheme */
// macOS 原生风格主题：全高毛玻璃侧边栏、统一内容区工具栏、系统强调色与 Bento 分组卡片。
defineTheme({
  apiVersion: 1,
  id: 'example.system',
  name: '系统原生',
  author: 'Clash Party 示例',
  version: '1.1.0',
  systemAccent: true,
  windowBackdrop: 'window',
  chart: 'area',
  cssVars: {
    theme: { radius: '10px' },
    light: {
      background: '#f5f5f7',
      card: '#ffffff',
      foreground: '#1d1d1f',
      primary: '#0066cc',
      'primary-foreground': '#ffffff',
      'muted-foreground': '#6e6e73',
      border: '#e5e5ea',
      sidebar: '#ececef',
      'sidebar-foreground': '#1d1d1f',
      'sidebar-accent': '#dcdce0',
      'chart-2': '#28cd41'
    },
    dark: {
      background: '#1e1e1e',
      card: '#2a2a2c',
      foreground: '#f5f5f7',
      primary: '#0066dc',
      'primary-foreground': '#ffffff',
      'muted-foreground': '#98989f',
      border: '#38383c',
      sidebar: '#232325',
      'sidebar-foreground': '#f5f5f7',
      'sidebar-accent': '#38383c',
      'chart-2': '#30d158'
    }
  },
  shell({ ui, compact }) {
    /** @type {ThemeNavOptions} */
    const nav = { ring: 'none', radius: 7, hoverBg: 'tint', transitionMs: 80 }
    /** @type {ThemePage[]} */
    const primaryPages = ['overview', 'proxies', 'profiles', 'connections']
    /** @type {ThemePage[]} */
    const toolPages = ['rules', 'traffic', 'logs']
    const sidebar = compact
      ? ui.stack(
          {
            width: 60,
            backdrop: 'sidebar',
            backdropBlending: 'behindWindow',
            bg: 'rail',
            bgAlpha: 0.35,
            align: 'center',
            padding: 8,
            gap: 4
          },
          ...primaryPages.map((p) => ui.nav(p, 'icon', nav)),
          ...toolPages.map((p) => ui.nav(p, 'icon', nav)),
          ui.spacer(),
          ui.nav('settings', 'icon', nav)
        )
      : ui.stack(
          {
            width: 206,
            backdrop: 'sidebar',
            backdropBlending: 'behindWindow',
            bg: 'rail',
            bgAlpha: 0.35,
            padding: 10,
            gap: 3
          },
          ...primaryPages.map((p) => ui.nav(p, 'sidebar', nav)),
          ui.stack({ height: 8 }, ui.spacer()),
          ...toolPages.map((p) => ui.nav(p, 'sidebar', nav)),
          ui.spacer(),
          ui.nav('settings', 'sidebar', nav)
        )
    return {
      top: [ui.slot('brand'), ui.spacer(), ui.slot('power')],
      topBackdrop: 'headerView',
      topBgAlpha: 0.45,
      topBorder: true,
      sidebar,
      body: ui.stack({ grow: true, bg: 'canvas', bgAlpha: 0.88 }, ui.page())
    }
  },
  nodes({ compact }) {
    return { columns: compact ? 1 : 2, fields: ['state', 'name', 'protocol'] }
  },
  dashboard({ ui, compact }) {
    const kpis = ui.row(
      { gap: 12 },
      ui.card(
        { grow: true, bg: 'surface', bgAlpha: 0.72, border: 'border', padding: 14, radius: 10 },
        ui.counter('download')
      ),
      ui.card(
        { grow: true, bg: 'surface', bgAlpha: 0.72, border: 'border', padding: 14, radius: 10 },
        ui.counter('upload')
      ),
      ui.card(
        { grow: true, bg: 'surface', bgAlpha: 0.72, border: 'border', padding: 14, radius: 10 },
        ui.counter('connections')
      )
    )
    const chartCard = ui.card(
      {
        glass: 'regular',
        bg: 'surface',
        bgAlpha: 0.65,
        border: 'border',
        padding: 16,
        gap: 10,
        radius: 12
      },
      ui.row(
        { align: 'center', gap: 10 },
        ui.value('profile', 'ink', 15, true),
        ui.value('core', 'muted', 12, false),
        ui.spacer(),
        ui.value('downloadTotal', 'muted', 12, false),
        ui.nav('traffic', 'button', { ring: 'none', hoverBg: 'tint', radius: 6 })
      ),
      ui.chart('area', compact ? 104 : 148)
    )
    const controls = compact
      ? [
          ui.card(
            { bg: 'surface', bgAlpha: 0.72, border: 'border', padding: 14, radius: 10 },
            ui.slot('segments')
          ),
          ui.card(
            { bg: 'surface', bgAlpha: 0.72, border: 'border', padding: 14, radius: 10 },
            ui.slot('network')
          )
        ]
      : [
          ui.row(
            { gap: 12, align: 'stretch' },
            ui.card(
              {
                grow: true,
                bg: 'surface',
                bgAlpha: 0.72,
                border: 'border',
                padding: 14,
                radius: 10
              },
              ui.slot('segments')
            ),
            ui.card(
              {
                grow: true,
                bg: 'surface',
                bgAlpha: 0.72,
                border: 'border',
                padding: 14,
                radius: 10
              },
              ui.slot('network')
            )
          )
        ]
    return [
      kpis,
      chartCard,
      ...controls,
      ui.card(
        { bg: 'surface', bgAlpha: 0.72, border: 'border', padding: 14, radius: 10 },
        ui.slot('exit')
      ),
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
