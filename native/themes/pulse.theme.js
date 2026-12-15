/* global defineTheme */
// 窄屏把右边的控制面板放入首页，给其他页面留出完整宽度。
defineTheme({
  apiVersion: 1,
  id: 'example.pulse',
  name: '脉冲控制台',
  author: 'Clash Party 示例',
  version: '1.0.0',
  chart: 'pulse',
  cssVars: {
    theme: { radius: '8px' },
    light: {
      background: '#f6f2ec',
      card: '#fffefd',
      foreground: '#1d1615',
      primary: '#ba4304',
      sidebar: '#211d1b',
      'sidebar-primary': '#ff9149',
      'chart-1': '#c34b00',
      'chart-2': '#755189'
    },
    dark: {
      background: '#0c0c0e',
      card: '#171719',
      foreground: '#f6f3ef',
      primary: '#ff832d',
      sidebar: '#101012',
      'sidebar-primary': '#ff9342',
      'chart-1': '#ff801d',
      'chart-2': '#ffd7a1'
    }
  },
  shell({ ui, compact }) {
    const top = [
      ui.slot('brand'),
      ui.spacer(),
      ui.value('core', 'muted', 12, false),
      ui.value('status', 'good', 13),
      ui.slot('power')
    ]
    /** @type {ThemePage[]} */
    const pages = ['overview', 'proxies', 'profiles', 'connections', 'rules', 'traffic', 'logs']
    const dock = ui.stack(
      { width: compact ? 60 : 86, bg: 'rail', align: 'center', padding: 9, gap: 4 },
      ...pages.map((p) => ui.nav(p, compact ? 'icon' : 'tile')),
      ui.spacer(),
      ui.nav('settings', 'icon')
    )
    const controls = ui.stack(
      { width: 260, gap: 16, padding: 16, bg: 'surface' },
      ui.text('网络接管', 'ink', 16, true),
      ui.slot('modes'),
      ui.slot('switches'),
      ui.slot('subscription'),
      ui.row(ui.slot('check'), ui.nav('profiles', 'button')),
      ui.spacer(),
      ui.row(ui.slot('reload'), ui.slot('restart')),
      ui.nav('core', 'button')
    )
    const wide = ui.row({ gap: 0, align: 'stretch' }, dock, ui.page(), controls)
    const slim = ui.row({ gap: 0, align: 'stretch' }, dock, ui.page())
    return {
      top,
      body: compact ? slim : wide,
      pages: { profiles: slim, proxies: slim, settings: slim }
    }
  },
  nodes() {
    return { columns: 1, fields: ['protocol', 'name', 'state'] }
  },
  dashboard({ ui, compact }) {
    const meters = ui.row(
      { align: 'end', gap: 28 },
      ui.stack(
        { grow: true },
        ui.text('↓  下载速率', 'download', 14, true),
        ui.value('download', 'ink', compact ? 41 : 48)
      ),
      ui.stack(
        { width: compact ? 160 : 180 },
        ui.text('↑  上传速率', 'upload', 14, true),
        ui.value('upload', 'upload', 24)
      )
    )
    const details = ui.row(ui.metric('connections'), ui.metric('memory'), ui.metric('mode'))
    return [
      ui.row(ui.text('实时流量', 'ink', 21, true), ui.spacer(), ui.nav('traffic', 'button')),
      meters,
      ui.when(
        'running',
        ui.chart('pulse', compact ? 130 : 260),
        ui.stack(
          { bg: 'surface', padding: 24, gap: 14 },
          ui.text('内核已停止', 'ink', 20, true),
          ui.text('启动内核后显示实时流量', 'muted', 13),
          ui.nav('core', 'button')
        )
      ),
      details,
      ui.row(
        { bg: 'surface', padding: 16, radius: 8 },
        ui.metric('downloadTotal'),
        ui.metric('uploadTotal'),
        ui.nav('logs', 'button')
      ),
      ui.stack({ height: 1, bg: 'border' }, ui.spacer()),
      ...(compact ? [ui.slot('modes'), ui.slot('switches'), ui.slot('profile')] : []),
      ui.row(
        ui.text('当前线路', 'muted', 13),
        ui.value('profile', 'ink', 15),
        ui.spacer(),
        ui.nav('proxies', 'button'),
        ui.nav('connections', 'button')
      ),
      ui.row(
        ui.text('网络设置', 'muted', 13),
        ui.spacer(),
        ui.nav('proxy'),
        ui.nav('tun'),
        ui.nav('dns'),
        ui.nav('sniffer')
      )
    ]
  }
})
