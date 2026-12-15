/* global defineTheme */
// 复制后换一个 id 即可并排安装。编辑文件后从主题商店重新导入。
defineTheme({
  apiVersion: 1,
  id: 'example.tidal',
  name: '潮汐',
  version: '1.0.0',
  author: 'Clash Party 示例',
  cssVars: {
    theme: { radius: '16px' },
    light: {
      background: '#eff5fc',
      foreground: '#10294b',
      card: '#ffffff',
      primary: '#194ded',
      sidebar: '#102e64',
      'sidebar-primary': '#95e9ff',
      'chart-1': '#154bdb',
      'chart-2': '#00807e'
    },
    dark: {
      background: '#080f21',
      foreground: '#e9f5ff',
      card: '#12203d',
      primary: '#9abaff',
      sidebar: '#152958',
      'sidebar-primary': '#85efd4',
      'chart-1': '#8dafff',
      'chart-2': '#65f5ce'
    }
  },
  // 共享中轴，上半区为下载，下半区为上传。实时数据由宿主绑定。
  chart({ line, fill, samples }) {
    const down = samples(0.59, -0.56)
    const up = samples(0.59, 0.39)
    for (let i = 1; i < 8; i++) {
      line(
        'grid',
        [
          [i / 8, 0],
          [i / 8, 1]
        ],
        1,
        0.65
      )
    }
    line('grid', [
      [0, 0.59],
      [1, 0.59]
    ])
    fill('download', [[0, 0.59], ...down, [1, 0.59]], 0.24)
    fill('upload', [[0, 0.59], ...up, [1, 0.59]], 0.28)
    line('download', down, 2.5)
    line('upload', up, 2)
  },
  shell({ ui, compact }) {
    const top = [
      ui.slot('brand'),
      ui.spacer(),
      ui.nav('overview'),
      ui.nav('proxies'),
      ui.nav('profiles'),
      ui.nav('connections')
    ]
    if (!compact) top.push(ui.nav('rules'), ui.nav('logs'), ui.nav('settings'))
    top.push(ui.spacer(), ui.slot('power'))
    const body = ui.stack({ gap: 0 }, ui.page(), ui.slot('status'))
    const tools = ui.stack(
      { width: 218, bg: 'rail', padding: 14, gap: 14 },
      ui.text('当前线路', 'railMuted', 12),
      ui.slot('subscription'),
      ui.text('网络工具', 'railMuted', 12),
      ui.nav('rules', 'button'),
      ui.nav('providers', 'button'),
      ui.nav('connections', 'button'),
      ui.spacer(),
      ui.nav('settings', 'button')
    )
    return { top, body, pages: { proxies: ui.row({ gap: 0, align: 'stretch' }, ui.page(), tools) } }
  },
  nodes({ compact }) {
    return { columns: compact ? 1 : 2, fields: ['state', 'name', 'protocol'], solid: true }
  },
  dashboard({ ui, compact }) {
    const live = ui.stack(
      { width: compact ? 314 : 390, gap: 8 },
      ui.row(
        ui.text('↓  实时下载', 'download', 14, true),
        ui.spacer(),
        ui.value('status', 'good', 14)
      ),
      ui.value('download', 'ink', compact ? 44 : 54),
      ui.row(ui.metric('upload'), ui.metric('connections'))
    )
    const graph = ui.stack(
      { grow: true, gap: 8 },
      ui.when(
        'running',
        ui.chart(undefined, compact ? 130 : 212),
        ui.stack(
          {
            height: compact ? 130 : 212,
            bg: 'inset',
            radius: 10,
            align: 'center',
            justify: 'center'
          },
          ui.text('内核已停止', 'ink', 18, true),
          ui.text('启动内核后显示实时流量', 'muted', 13)
        )
      ),
      ui.row(
        ui.text('↓ 下载', 'download', 12),
        ui.text('↑ 上传', 'upload', 12),
        ui.spacer(),
        ui.text('最近 60 个采样', 'muted', 12)
      )
    )
    const overview = ui.card({ padding: compact ? 16 : 24 }, ui.row({ gap: 25 }, live, graph))
    const profile = ui.stack(
      { bg: 'rail', radius: 16, padding: 18, grow: true, gap: 14 },
      ui.text('当前订阅', 'onRail', 16, true),
      ui.slot('subscription'),
      ui.row(ui.nav('profiles', 'button'), ui.slot('check'))
    )
    const switches = ui.card(
      { grow: true },
      ui.text('网络接管', 'ink', 16, true),
      ui.slot('modes'),
      ui.slot('switches')
    )
    const engine = ui.card(
      { grow: true },
      ui.text('内核管理', 'ink', 16, true),
      ui.value('core', 'accent', 23),
      ui.row(ui.nav('core', 'button'), ui.slot('restart')),
      ui.row(ui.slot('reload'), ui.nav('logs', 'button'))
    )
    return [
      ui.row(
        ui.text('网络概览', 'ink', 24, true),
        ui.spacer(),
        ui.nav('traffic'),
        compact ? ui.nav('settings') : ui.nav('dns')
      ),
      overview,
      ui.row({ align: 'stretch', gap: 14 }, profile, switches, engine),
      ui.row(
        { bg: 'surface', radius: 16, padding: 16 },
        ui.metric('downloadTotal'),
        ui.metric('uploadTotal'),
        ui.metric('memory'),
        ui.nav('providers'),
        ui.nav('overrides')
      )
    ]
  }
})
