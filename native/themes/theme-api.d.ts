type ThemePage =
  | 'overview'
  | 'profiles'
  | 'proxies'
  | 'connections'
  | 'traffic'
  | 'portrait'
  | 'rules'
  | 'providers'
  | 'logs'
  | 'overrides'
  | 'core'
  | 'proxy'
  | 'tun'
  | 'dns'
  | 'sniffer'
  | 'settings'
  | 'themes'
type ThemeDestination = ThemePage | `custom:${string}`
type ThemeCondition =
  'running' | 'configured' | 'dark' | 'systemProxy' | 'tun' | `setting:${string}`
type ThemePreview =
  'rules' | 'dns' | 'overrides' | 'proxy' | 'tun' | 'core' | 'sniffer' | 'navigation' | 'portrait'
type ThemeTone =
  | 'ink'
  | 'muted'
  | 'accent'
  | 'download'
  | 'upload'
  | 'canvas'
  | 'surface'
  | 'inset'
  | 'tint'
  | 'primary'
  | 'onPrimary'
  | 'rail'
  | 'onRail'
  | 'railMuted'
  | 'railAccent'
  | 'border'
  | 'good'
type ThemeMetric =
  | 'download'
  | 'upload'
  | 'connections'
  | 'memory'
  | 'status'
  | 'mode'
  | 'profile'
  | 'core'
  | 'downloadTotal'
  | 'uploadTotal'
type ThemeSlot =
  | 'brand'
  | 'modes'
  | 'power'
  | 'subscription'
  | 'switches'
  | 'status'
  | 'title'
  | 'commands'
  | 'pin'
  | 'sidebar'
  | 'profile'
  | 'traffic'
  | 'controls'
  | 'check'
  | 'restart'
  | 'reload'
  | 'engine'
  | 'segments'
  | 'network'
  | 'currentRoute'
  | 'routes'
  | 'node'
  | 'exit'
  | 'services'
  | 'quota'
type ThemeService =
  | 'chatgpt'
  | 'claude'
  | 'discord'
  | 'bilibili'
  | 'google'
  | 'github'
  | 'youtube'
  | 'gemini'
  | 'netflix'
  | 'disney'
  | 'prime'
  | 'spotify'
  | 'tiktok'
interface ThemeServiceLayout {
  items?: readonly ThemeService[]
  limit?: number
  columns?: 1 | 2 | 3 | 4
  showIp?: boolean
  showRegion?: boolean
  showIcon?: boolean
  gap?: number
  iconSize?: number
  fontSize?: number
}
type ThemeToken =
  | 'background'
  | 'foreground'
  | 'card'
  | 'primary'
  | 'primary-foreground'
  | 'accent'
  | 'accent-foreground'
  | 'ring'
  | 'muted'
  | 'muted-foreground'
  | 'secondary'
  | 'border'
  | 'input'
  | 'positive'
  | 'destructive'
  | 'sidebar'
  | 'sidebar-foreground'
  | 'sidebar-accent'
  | 'sidebar-border'
  | 'sidebar-primary'
  | 'chart-1'
  | 'chart-2'
type ThemeColors = Partial<Record<ThemeToken, string>>
type ThemePlot =
  | 'lines'
  | 'pulse'
  | 'bars'
  | 'wave'
  | 'area'
  | 'uploadArea'
  | 'sunset'
  | 'matrix'
  | 'scope'
  | 'orbit'
  | 'ribbon'
  | 'mist'
  | ((pen: ThemePen) => void)
type ThemeChannel = 'download' | 'upload' | 'grid'
type ThemePoint = [x: number, y: number, scale?: number]
interface ThemePen {
  samples(baseline?: number, scale?: number): ThemePoint[]
  line(channel: ThemeChannel, points: ThemePoint[], width?: number, opacity?: number): void
  fill(channel: ThemeChannel, points: ThemePoint[], opacity?: number): void
}
interface ThemeWidget {
  readonly __widget: unique symbol
}
interface ThemeBox {
  bg?: ThemeTone
  border?: ThemeTone
  radius?: number
  padding?: number
  gap?: number
  width?: number
  widthPercent?: number
  height?: number
  grow?: boolean
  align?: 'start' | 'center' | 'end' | 'stretch'
  justify?: 'start' | 'center' | 'end' | 'between'
}
interface ThemeGroup<Style extends ThemeBox = ThemeBox> {
  (...children: ThemeWidget[]): ThemeWidget
  (style: Style, ...children: ThemeWidget[]): ThemeWidget
}
interface ThemeUI {
  row: ThemeGroup
  stack: ThemeGroup
  card: ThemeGroup<ThemeBox & { to?: ThemeDestination }>
  preview(kind: ThemePreview): ThemeWidget
  setting(key: string): ThemeWidget
  navOrder(): ThemeWidget
  banner(artwork: 'sunset', content: ThemeWidget): ThemeWidget
  counter(
    key: 'download' | 'upload' | 'connections' | 'uploadCard' | 'downloadCard' | 'connectionsInline'
  ): ThemeWidget
  text(text: string, tone?: ThemeTone, size?: number, bold?: boolean): ThemeWidget
  value(key: ThemeMetric, tone?: ThemeTone, size?: number, bold?: boolean): ThemeWidget
  metric(key: ThemeMetric): ThemeWidget
  chart(style?: ThemePlot, height?: number, stretch?: boolean): ThemeWidget
  nav(page: ThemeDestination, style?: 'icon' | 'tab' | 'tile' | 'button' | 'pill'): ThemeWidget
  slot(name: ThemeSlot): ThemeWidget
  slot(name: 'services', options: ThemeServiceLayout): ThemeWidget
  when(condition: ThemeCondition, yes: ThemeWidget, no: ThemeWidget): ThemeWidget
  spacer(): ThemeWidget
  page(): ThemeWidget
}
type NodeField = 'name' | 'state' | 'protocol'
interface ThemeContext {
  compact: boolean
  ui: ThemeUI
}
declare function defineTheme(plugin: {
  apiVersion: 1
  id: string
  name: string
  author: string
  version: string
  chart?: ThemePlot
  fullBleed?: boolean
  dashboardScroll?: boolean
  settings?: Record<string, { label: string; default: boolean }>
  pages?: Record<
    string,
    {
      title: string
      icon?: 'grid' | 'sliders' | 'bookmark' | 'layers'
      render(context: ThemeContext): ThemeWidget[]
    }
  >
  cssVars: { theme?: ThemeColors & { radius?: string }; light?: ThemeColors; dark?: ThemeColors }
  nodes?(context: ThemeContext): {
    columns: 1 | 2 | 3 | 4 | 5
    fields: [NodeField, NodeField, NodeField]
    solid?: boolean
  }
  shell?(context: ThemeContext): {
    top?: ThemeWidget[]
    body: ThemeWidget
    pages?: Partial<Record<Exclude<ThemePage, 'themes'>, ThemeWidget>>
  }
  dashboard?(context: ThemeContext): ThemeWidget[]
}): void
