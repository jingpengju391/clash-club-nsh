/* global defineTheme */
// macOS 液态玻璃主题：全窗通透材质、全高毛玻璃侧边栏、顶部模式切换与 Liquid Glass Bento 卡片。
defineTheme({
  apiVersion: 1,
  id: 'example.system',
  name: '系统原生',
  author: 'Clash Party 示例',
  version: '1.2.0',
  systemAccent: true,
  windowBackdrop: 'window',
  chart: 'wave',
  cssVars: {
    theme: { radius: '12px' },
    light: {
      background: '#f5f5f7',
      card: '#ffffff',
      foreground: '#1d1d1f',
      primary: '#0066cc',
      'primary-foreground': '#ffffff',
      'muted-foreground': '#5a5a60',
      border: '#d8d8de',
      sidebar: '#ececef',
      'sidebar-foreground': '#1d1d1f',
      'sidebar-accent': '#ffffff',
      'chart-2': '#28cd41'
    },
    dark: {
      background: '#1c1c1e',
      card: '#ffffff',
      foreground: '#f5f5f7',
      primary: '#0066dc',
      'primary-foreground': '#ffffff',
      'muted-foreground': '#a8a8b0',
      border: '#48484c',
      sidebar: '#2c2c2e',
      'sidebar-foreground': '#f5f5f7',
      'sidebar-accent': '#545458',
      'chart-2': '#30d158'
    }
  },
  shell({ ui, compact }) {
    /** @type {ThemeNavOptions} */
    const nav = { ring: 'none', radius: 8, hoverBg: 'tint', transitionMs: 80 }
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
            width: 210,
            backdrop: 'sidebar',
            backdropBlending: 'behindWindow',
            padding: 12,
            gap: 4
          },
          ui.row(
            { align: 'center', gap: 8, padding: 4 },
            ui.slot('brand'),
            ui.spacer(),
            ui.value('status', 'good', 12, true)
          ),
          ui.stack({ height: 6 }, ui.spacer()),
          ...primaryPages.map((p) => ui.nav(p, 'sidebar', nav)),
          ui.stack({ height: 10 }, ui.spacer()),
          ...toolPages.map((p) => ui.nav(p, 'sidebar', nav)),
          ui.spacer(),
          ui.row({ padding: 6 }, ui.value('core', 'muted', 11, false)),
          ui.nav('settings', 'sidebar', nav)
        )
    return {
      top: [
        ui.value('profile', 'ink', 15, true),
        ui.spacer(),
        ui.slot('segments'),
        ui.slot('power')
      ],
      topBgAlpha: 0,
      topBorder: false,
      sidebar,
      body: ui.stack({ grow: true }, ui.page())
    }
  },
  nodes({ compact }) {
    return { columns: compact ? 1 : 2, fields: ['state', 'name', 'protocol'] }
  },
  dashboard({ ui, compact }) {
    /** @type {ThemeBox} */
    const glassCard = {
      glass: 'regular',
      bg: 'surface',
      bgAlpha: 0.14,
      border: 'border',
      padding: 14,
      radius: 14
    }
    const kpis = ui.row(
      { gap: 12, align: 'stretch' },
      ui.card({ ...glassCard, grow: true }, ui.metric('status'), ui.metric('mode')),
      ui.card({ ...glassCard, grow: true }, ui.counter('connections')),
      ui.card({ ...glassCard, grow: true }, ui.metric('downloadTotal'), ui.metric('uploadTotal'))
    )
    const chartCard = ui.card(
      { ...glassCard, widthPercent: compact ? 100 : 64, padding: 16, gap: 10 },
      ui.row({ gap: 20 }, ui.counter('upload'), ui.counter('download')),
      ui.chart('wave', compact ? 110 : 156)
    )
    const switchCard = ui.card(
      { ...glassCard, grow: true, padding: 16, gap: 12 },
      ui.text('网络接管', 'muted', 12, true),
      ui.slot('network'),
      ui.spacer(),
      ui.slot('exit')
    )
    const middle = compact
      ? [chartCard, switchCard]
      : [ui.row({ gap: 12, align: 'stretch' }, chartCard, switchCard)]
    return [
      kpis,
      ...middle,
      ui.card(
        glassCard,
        ui.slot('services', {
          items: ['github', 'chatgpt', 'claude', 'gemini', 'youtube', 'netflix'],
          limit: compact ? 4 : 6,
          columns: compact ? 2 : 3,
          showIp: !compact,
          showRegion: true,
          gap: 10
        })
      )
    ]
  }
})
