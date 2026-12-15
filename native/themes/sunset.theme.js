/* global defineTheme */
// 横幅中只有风景，所有读数、开关与线路都由原生组件实时更新。
defineTheme({
  apiVersion: 1,
  id: 'example.sunset',
  name: '日落橘猫',
  version: '1.0.0',
  author: 'Clash Party',
  fullBleed: true,
  chart: 'area',
  cssVars: {
    theme: { radius: '15px' },
    light: {
      background: '#fff9f1',
      card: '#fff3e6',
      foreground: '#38190f',
      primary: '#581a35',
      'primary-foreground': '#fffaf4',
      'muted-foreground': '#715449',
      muted: '#f3e3d4',
      secondary: '#f7e5d5',
      border: '#e7cdb8',
      input: '#d7b298',
      accent: '#ffead5',
      'accent-foreground': '#983508',
      ring: '#eb560e',
      positive: '#347516',
      'chart-1': '#be4306',
      'chart-2': '#77253b'
    },
    dark: {
      background: '#21151a',
      card: '#2c1c21',
      foreground: '#fff0df',
      primary: '#ffbc95',
      'primary-foreground': '#421828',
      'muted-foreground': '#d5b7ac',
      muted: '#432c32',
      secondary: '#512f32',
      border: '#58383c',
      input: '#885457',
      accent: '#512d27',
      'accent-foreground': '#ffbd8c',
      ring: '#ff924e',
      positive: '#a2dc88',
      'chart-1': '#ff9955',
      'chart-2': '#ffb4c2'
    }
  },
  shell({ ui }) {
    /** @type {ThemePage[]} */
    const pages = ['overview', 'proxies', 'profiles', 'connections', 'logs', 'settings']
    return {
      top: [
        ui.slot('brand'),
        ui.spacer(),
        ...pages.map((page) => ui.nav(page, 'pill')),
        ui.spacer()
      ],
      body: ui.page()
    }
  },
  nodes({ compact }) {
    return { columns: compact ? 2 : 3, fields: ['state', 'name', 'protocol'] }
  },
  dashboard({ ui, compact }) {
    const hero = ui.banner(
      'sunset',
      ui.stack(
        { widthPercent: 30, gap: compact ? 8 : 10, justify: 'between' },
        ui.slot('engine'),
        ui.slot('segments'),
        ui.slot('network'),
        ui.row({ height: 1, bg: 'border' }, ui.spacer()),
        ui.slot('currentRoute')
      )
    )
    const divider = ui.stack({ width: 1, bg: 'border' }, ui.spacer())
    const traffic = ui.stack(
      { grow: true, gap: compact ? 14 : 24 },
      ui.row(
        { align: 'stretch', gap: compact ? 10 : 20 },
        ui.counter('download'),
        divider,
        ui.counter('upload'),
        divider,
        ui.counter('connections')
      ),
      ui.when(
        'running',
        ui.chart('area', compact ? 86 : 110, true),
        ui.stack(
          {
            bg: 'surface',
            radius: 12,
            height: compact ? 84 : 116,
            gap: 6,
            justify: 'center',
            align: 'center'
          },
          ui.text('暂无实时流量', 'ink', 16, true),
          ui.text('启动内核后显示下载速率曲线', 'muted', 13)
        )
      )
    )
    const routes = ui.stack(
      { widthPercent: 40, gap: compact ? 12 : 22, justify: 'between' },
      ui.slot('quota'),
      ui.slot('routes')
    )
    return [
      hero,
      ui.row(
        { padding: compact ? 16 : 24, gap: compact ? 14 : 22, align: 'stretch', grow: true },
        traffic,
        divider,
        routes
      )
    ]
  }
})
