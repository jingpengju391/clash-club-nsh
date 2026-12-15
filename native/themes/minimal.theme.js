/* global defineTheme */
defineTheme({
  apiVersion: 1,
  id: 'example.harbor',
  name: '港湾',
  author: 'Clash Party 示例',
  version: '1.0.0',
  cssVars: { light: { primary: '#006b60' }, dark: { primary: '#61e4c8' } },
  shell({ ui, compact }) {
    /** @type {ThemePage[]} */
    const pages = ['overview', 'proxies', 'profiles', 'connections', 'settings']
    if (!compact) pages.splice(4, 0, 'traffic', 'logs')
    return {
      top: [ui.slot('brand'), ui.spacer(), ui.slot('modes'), ui.spacer(), ui.slot('power')],
      body: ui.stack(
        { gap: 0 },
        ui.page(),
        ui.row(
          { bg: 'surface', padding: 10, justify: 'center' },
          ...pages.map((page) => ui.nav(page))
        )
      )
    }
  }
})
