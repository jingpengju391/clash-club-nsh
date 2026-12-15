# 编写 NSH 主题插件

主题是一个 UTF-8 的 `.js` 文件。用 JavaScript 组合窗口导航、工作区、概览、图表和节点行，Rust 负责原生渲染与交互。使用本目录的 [theme-api.d.ts](theme-api.d.ts) 和 [jsconfig.json](jsconfig.json) 可以在编辑器里获得代码补全。

## 试用和修改

1. 在「主题商店」中选择「日落橘猫」并点「保存 JS」，或复制 [sunset.theme.js](sunset.theme.js)。改用自己的 `id`、`name` 和 `author`。
2. 修改 `shell`、`dashboard` 或 `nodes`。例如，将 `shell` 中的 `pages` 换成 `['overview', 'profiles', 'proxies', 'traffic', 'settings']`，再把 `dashboard` 中 `traffic` 和 `routes` 的位置互换。
3. 在商店点「导入 JS 插件」，选择文件并预览。首次安装点「安装并使用」。想继续修改时按 Esc，编辑原文件后再次导入。
4. 更新已有主题时保留 `id`、修改 `version`，预览后点「更新并使用」。同 ID 的安装会替换旧内容，另存为不同的 ID 可以同时保留两个版本。请自己保留源文件。

预览使用真实控件。切换节点、启停内核或修改设置会立即生效。取消预览只还原界面。若导航设计不合适，使用右上角的调色板图标或 `Ctrl+K`（macOS 用 `⌘K`）回到商店。

## 一个可直接导入的例子

这个例子把导航放到窗口底部，概览显示实时速度、下载曲线和开关。文件只调用一次 `defineTheme`。

```js
/* global defineTheme */
defineTheme({
  apiVersion: 1,
  id: 'local.apricot',
  name: '杏色',
  author: '本地示例',
  version: '1.0.0',
  cssVars: {
    theme: { radius: '12px' },
    light: { primary: '#60203a', background: '#fff9f1', ring: '#d64e10' },
    dark: { primary: '#ffb489', background: '#21151a', ring: '#ff924e' }
  },
  shell({ ui }) {
    return {
      top: [ui.slot('brand'), ui.spacer(), ui.slot('power')],
      body: ui.stack(
        { gap: 0 },
        ui.page(),
        ui.row(
          { bg: 'surface', padding: 10, justify: 'center' },
          ui.nav('overview', 'pill'),
          ui.nav('proxies', 'pill'),
          ui.nav('profiles', 'pill'),
          ui.nav('settings', 'pill')
        )
      )
    }
  },
  dashboard({ ui, compact }) {
    return [
      ui.row(ui.counter('download'), ui.counter('upload'), ui.counter('connections')),
      ui.chart('area', compact ? 90 : 160),
      ui.card(ui.slot('segments'), ui.slot('network'))
    ]
  }
})
```

其他完整示例有[日落橘猫](sunset.theme.js)的全宽插画与快捷选点、[潮汐](tidal.theme.js)的自定义图表与分页面布局、[脉冲控制台](pulse.theme.js)的图标侧栏和右侧面板，以及[港湾](minimal.theme.js)的底部导航。第三方文件不需要在 Rust 中注册。

## API v1

| 入口                         | 用途                                                                                                                                                                                          |
| ---------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `cssVars`                    | 共用值放在 `theme` 中，`light` 和 `dark` 分别覆盖。两套外观都需要 `primary`，可以共用。`theme.radius` 接受 0–24 px。颜色使用 NSH 支持的格式，如 `#ff924e`。宿主会调整部分文字和控件的对比度。 |
| `shell({ ui, compact })`     | 返回 `{ top, body, pages }`。`top` 为可选的标题栏组件数组，`body` 为默认布局，`pages` 按页面名覆盖工作区，如 `{ proxies: ui.row(ui.page(), tools) }`。每个工作区恰好放一个 `ui.page()`。      |
| `dashboard({ ui, compact })` | 返回概览组件数组。设置顶层 `fullBleed: true` 可以由插件安排页面边距，适合通栏插画。                                                                                                           |
| `nodes({ compact })`         | 返回 `{ columns: 3, fields: ['state', 'name', 'protocol'], solid: false }`。列数 1–5，三个字段各一次。手动指定的列数优先。搜索、选点、测速和虚拟列表由宿主处理。                              |
| `chart`                      | 顶层默认图表。可以用 `'area'` 绘制下载速率，`'wave'` 绘制双曲线，或传入绘图函数。                                                                                                             |

三个布局函数分别生成宽版和紧凑版。窗口宽度小于 1050 时采用紧凑版。全宽概览在可用高度不足 605 时也采用紧凑版。这三个函数均可省略，未定义的部分沿用原生布局。宿主始终保留命令面板、主题商店、弹窗、错误提示和撤销入口。

### 组件

- `ui.row`、`ui.stack`、`ui.card` 的第一个参数可以是样式对象，其余参数是子组件。支持 `gap`、`padding`、`radius`、`bg`、`border`、`align`、`justify`、`grow`、`width`、`widthPercent` 和 `height`。固定宽度与百分比宽度二选一。`ui.spacer()` 占据剩余空间。
- `ui.text` 放置静态文字，`ui.value`、`ui.metric`、`ui.counter` 显示实时值。`ui.when('running', yes, no)` 由宿主根据状态切换内容，也支持 `configured`、`dark`、`systemProxy`、`tun`。`ui.page()` 不能放进条件分支。
- `ui.nav(page, style)` 生成可点击的导航，样式可选 `tab`、`pill`、`icon`、`tile`、`button`。页面名、颜色和读数的完整列表见 [theme-api.d.ts](theme-api.d.ts)。
- `ui.banner('sunset', content)` 在概览中叠放内置风景插画与原生前景。每个布局最多一个横幅。目前只支持随应用提供的 `sunset` 插画，不接受路径、网址或外部资源。
- `ui.slot(name)` 嵌入原生操作区域。`engine` 控制内核，`segments` 切换模式，`network` 显示系统代理和虚拟网卡，`quota` 显示订阅及配额。`currentRoute` 和 `routes` 仅用于概览，按需读取手动选择组。规则模式使用第一个可见选择组，全局模式使用 `GLOBAL`。每个布局中同一个插槽只能出现一次。
- `ui.chart(style, height, stretch)` 选择图表、指定高度并决定是否占用额外空间。省略 `style` 时用顶层图表。

### 自定义曲线

绘图函数在导入时执行。`samples(baseline, scale)` 返回 60 个采样位置，每个点是 `[x, y, scale]`。`x`、`y` 取值 0–1，原点在左上角。纵坐标由宿主按 `y + scale × 归一化采样值` 计算，限制在图内。两个通道共用最高上下行速率作为分母。固定点可省略 `scale`。`grid` 通道只接受固定点。

```js
function draw({ samples, line, fill }) {
  const down = samples(0.65, -0.6)
  const up = samples(0.65, 0.3)
  fill('download', [[0, 0.65], ...down, [1, 0.65]], 0.25)
  line('download', down, 2)
  line('upload', up, 1.5)
}
```

在 `defineTheme` 对象里写 `chart: draw`，或对某个组件使用 `ui.chart(draw, 150)`。每个布局最多三个图表。单个自定义图表最多 48 条路径、1200 个点。

## 运行和保存

只导入可信文件。导入时 QuickJS 运行脚本并生成布局数据。脚本没有 Node、文件、网络、订阅正文、系统代理接口或任意原生回调，交互通过宿主定义的组件完成。安装后只保存校验过的数据到 `themes.json`。重启、窗口缩放和实时流量更新都不会重新运行第三方脚本。

单个源文件最多 128 KiB，生成的主题最多 64 KiB。QuickJS 设置 16 MiB 堆、256 KiB 栈和 250 ms 协作式中断。每个布局最多 96 个组件、8 层嵌套，每个容器最多 24 个子组件。主题库最多 64 个插件和 2 MiB。校验未通过时保留原有主题。主题库损坏时应用临时回退到经典橙。

仓库内可运行 `nub run typecheck:themes` 检查示例类型，运行 `cargo test --locked --manifest-path native/Cargo.toml --lib theme` 检查插件解析和主题切换。
