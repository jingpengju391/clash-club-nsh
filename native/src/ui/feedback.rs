//! Only small labels/IDs live here. Drafts and the last committed status
//! stay separate from optimistic state, including during a failed reload.
use super::*;
use crate::engine::events::{CoreProgress, LOG_HISTORY, Log};
use std::collections::VecDeque;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Intent {
    Theme,
    Mode(String),
    Profile(String),
    Proxy(String, String),
    Rule(usize, bool),
    Save,
    Download,
    Update(Kind, String),
    Remove(String),
    Restore,
    Core(Page, &'static str, &'static str, Option<bool>),
    Check,
    Load(Page),
    Test,
}

impl Intent {
    pub(super) fn from_action(s: State, action: &Action) -> Option<Self> {
        use Action as A;
        Some(match action {
            A::ExportThemeExample(..) | A::InspectTheme(_) | A::SaveThemes(_) => Self::Theme,
            A::Change(Change::Set(p)) if p["mode"].is_string() => {
                Self::Mode(string(p, "mode").into())
            }
            A::Change(Change::SelectProfile(id)) => Self::Profile(id.clone()),
            A::Change(Change::Remove(kind, id)) => Self::Remove(
                s.config()?
                    .item(*kind, id)
                    .map(|v| string(v, "name").to_string())
                    .unwrap_or_default(),
            ),
            A::Change(
                Change::Add(..)
                | Change::Write(_)
                | Change::Rename(..)
                | Change::Source(..)
                | Change::Aggregate { .. }
                | Change::WireGuard { .. },
            ) => Self::Save,
            A::Change(Change::Settings(p)) if p.get("webdavUrl").is_some() => Self::Save,
            A::Fetch(..) => Self::Download,
            A::RefreshItem(kind, id) => Self::Update(*kind, id.clone()),
            A::SelectProxy(group, node) => Self::Proxy(group.clone(), node.clone()),
            A::ToggleRule(id, disabled) => Self::Rule(*id, *disabled),
            A::UndoRemoval(_) => Self::Restore,
            A::Start => Self::Core(Page::Core, "启动内核", "正在启动内核…", None),
            A::SystemProxy(true) => {
                Self::Core(Page::Proxy, "开启代理", "正在开启系统代理…", Some(true))
            }
            A::SystemProxy(false) => {
                Self::Core(Page::Proxy, "关闭代理", "正在关闭系统代理…", Some(false))
            }
            A::Tun(true) => Self::Core(Page::Tun, "开启网卡", "正在开启虚拟网卡…", Some(true)),
            A::Tun(false) => Self::Core(Page::Tun, "关闭网卡", "正在关闭虚拟网卡…", Some(false)),
            #[cfg(target_os = "macos")]
            A::AuthorizeSmart { enable_tun: true } => {
                Self::Core(Page::Tun, "授权网卡", "正在授权虚拟网卡…", Some(true))
            }
            A::Restart => Self::Core(Page::Core, "重启内核", "正在重启内核…", None),
            A::Stop => Self::Core(Page::Core, "停止内核", "正在停止内核…", None),
            A::Reload => Self::Core(Page::Core, "重载配置", "正在重载配置…", None),
            A::Check => Self::Check,
            A::View(Some(
                page @ (Page::Proxies | Page::Providers | Page::Rules | Page::Traffic),
            )) => Self::Load(*page),
            A::Usage(..) => Self::Load(Page::Traffic),
            A::ViewRoutes => Self::Load(Page::Overview),
            A::Refresh => Self::Load(s.page.get_untracked()),
            A::Delay(_) => Self::Test,
            _ => return None,
        })
    }

    fn message(&self) -> &'static str {
        match self {
            Self::Theme => "正在处理主题…",
            Self::Mode(_) => "正在切换模式…",
            Self::Profile(_) => "正在切换订阅…",
            Self::Proxy(..) => "正在切换节点…",
            Self::Rule(..) => "正在更新规则…",
            Self::Save => "正在保存…",
            Self::Download => "正在下载配置…",
            Self::Update(..) => "正在更新配置…",
            Self::Remove(_) => "正在删除…",
            Self::Restore => "正在恢复…",
            Self::Core(_, _, message, _) => message,
            Self::Check => "正在检查配置…",
            Self::Load(_) => "正在加载…",
            Self::Test => "正在测速…",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Feedback {
    serial: Stored<u64>,
    pending: Signal<Vec<(u64, Intent)>>,
    phase: Signal<Option<(u64, CoreProgress)>>,
    pub submitting: Signal<Option<u64>>,
    pub form_notice: Signal<Option<(bool, String)>>,
    pub removal: Signal<Option<(u64, String)>>,
    pub cleared: Stored<VecDeque<Log>>,
    pub can_restore_logs: Signal<bool>,
    pub load_error: Signal<Option<(Page, String)>>,
}

impl Feedback {
    pub fn new() -> Self {
        Self {
            serial: stored(0),
            pending: signal(Vec::new()),
            phase: signal(None),
            submitting: signal(None),
            form_notice: signal(None),
            removal: signal(None),
            cleared: stored(VecDeque::new()),
            can_restore_logs: signal(false),
            load_error: signal(None),
        }
    }

    pub fn next(self) -> u64 {
        self.serial.with(|v| {
            *v += 1;
            *v
        })
    }

    pub fn reset(self) {
        self.pending.set(Vec::new());
        self.phase.set(None);
        self.submitting.set(None);
        self.form_notice.set(None);
        self.removal.set(None);
        self.cleared.replace(VecDeque::new());
        self.can_restore_logs.set(false);
    }

    pub fn duplicate(self, next: &Intent) -> bool {
        use Intent::*;
        self.pending.with_untracked(|v| {
            v.iter().any(|(_, current)| match (current, next) {
                (Load(_), Load(_)) => false, // changing views must still reach the backend
                (Proxy(group, _), Proxy(g, _)) => group == g,
                (Rule(i, _), Rule(j, _)) => i == j,
                (Core(a, ..), Core(b, ..)) => *a == Page::Core || *b == Page::Core || a == b,
                (Profile(_), Profile(_)) | (Mode(_), Mode(_)) | (Remove(_), Remove(_)) => true,
                _ => current == next,
            })
        })
    }

    pub fn start(self, id: u64, intent: Intent) {
        if matches!(intent, Intent::Save | Intent::Download) {
            self.form_notice.set(None);
            self.submitting.set(Some(id));
        }
        if matches!(intent, Intent::Load(_)) {
            self.load_error.set(None);
        }
        self.pending.update(|v| v.push((id, intent)));
    }

    pub fn find<T>(self, mut select: impl FnMut(&Intent) -> Option<T>) -> Option<T> {
        self.pending
            .with(|list| list.iter().rev().find_map(|(_, i)| select(i)))
    }

    pub fn has(self, predicate: impl Fn(&Intent) -> bool) -> bool {
        self.find(|i| predicate(i).then_some(())).is_some()
    }

    pub fn failed(self, page: Page) -> bool {
        self.load_error
            .with(|error| error.as_ref().is_some_and(|(p, _)| *p == page))
    }

    pub fn switch_pending(self, target: Page) -> bool {
        self.has(|i| matches!(i, Intent::Core(page, ..) if *page == target || *page == Page::Core))
    }

    fn switch_target(self, page: Page) -> Option<bool> {
        self.find(|i| match i {
            Intent::Core(p, _, _, target) if *p == page => *target,
            _ => None,
        })
    }

    pub fn switch_progress(self, page: Page) -> &'static str {
        let Some(on) = self.switch_target(page) else {
            return "";
        };
        if self.pending.with(|v| {
            v.iter()
                .find_map(|(_, intent)| match intent {
                    Intent::Core(p, ..) => Some(*p != page),
                    _ => None,
                })
                .unwrap_or_default()
        }) {
            "排队中"
        } else if on {
            "开启中"
        } else {
            "关闭中"
        }
    }

    // Network changes run in dispatch order. A queued switch must not
    // replace the progress of the operation still owning the core.
    fn current_core(self) -> Option<(u64, &'static str, &'static str)> {
        self.pending.with(|v| {
            v.iter().find_map(|(id, intent)| match intent {
                Intent::Core(_, title, message, _) => Some((*id, *title, *message)),
                _ => None,
            })
        })
    }

    pub fn core_pending(self) -> bool {
        self.current_core().is_some()
    }

    pub fn core_message(self) -> Option<&'static str> {
        self.current_core().map(|(_, _, message)| message)
    }

    pub fn update_phase(self, id: u64, phase: CoreProgress) {
        if self.current_core().is_some_and(|(key, ..)| key == id) {
            self.phase.set(Some((id, phase)));
        }
    }

    fn phase_title(self) -> Option<&'static str> {
        Some(match self.phase.get()?.1 {
            CoreProgress::Releasing => "释放端口",
            CoreProgress::WaitingPort { .. } => "等待端口",
            CoreProgress::Activating => "启用端口",
            CoreProgress::ApplyingProxy => "设置代理",
        })
    }

    pub fn core_title(self) -> Option<&'static str> {
        self.phase_title()
            .or_else(|| self.current_core().map(|(_, title, _)| title))
    }

    pub fn port_wait(self) -> Option<String> {
        match self.phase.get()?.1 {
            CoreProgress::WaitingPort { port, seconds } => Some(format!("{port} · {seconds} 秒")),
            _ => None,
        }
    }

    pub fn progress(self) -> Option<&'static str> {
        self.find(|i| Some(i.message()))
    }

    pub fn status_progress(self) -> Option<String> {
        if let Some(title) = self.phase_title() {
            return Some(match self.port_wait() {
                Some(detail) => format!("{title} {detail}"),
                None => format!("正在{title}…"),
            });
        }
        self.core_message()
            .or_else(|| self.progress())
            .map(str::to_owned)
    }

    pub fn updating(self, kind: Kind, id: &str) -> bool {
        self.has(|i| matches!(i,Intent::Update(k,key) if *k==kind && key==id))
    }
}

impl State {
    // Only the switch thumb follows the request. Actions and configuration
    // continue to read the last status confirmed by the engine.
    pub fn switch_on(self, page: Page) -> bool {
        self.feedback
            .switch_target(page)
            .unwrap_or_else(|| match page {
                Page::Proxy => self.system_proxy(),
                Page::Tun => self.tun(),
                _ => false,
            })
    }

    pub(super) fn completed(self, id: u64, result: Result<(), String>) {
        let f = self.feedback;
        let mut done = None;
        f.pending.update(|v| {
            if let Some(i) = v.iter().position(|(key, _)| *key == id) {
                done = Some(v.remove(i).1);
            }
        });
        let Some(intent) = done else { return };
        if f.phase.get_untracked().is_some_and(|(key, _)| key == id) {
            f.phase.set(None);
        }
        let from_form = f.submitting.get_untracked() == Some(id);
        if from_form {
            f.submitting.set(None)
        }
        if let Intent::Load(page) = intent {
            if self.page.get_untracked() != page
                || f.has(|i| matches!(i,Intent::Load(p) if *p==page))
            {
                return;
            }
            f.load_error
                .set(result.err().map(|message| (page, message)));
            return;
        }
        if let Err(error) = result {
            if matches!(intent, Intent::Test) {
                self.testing.set(false)
            }
            let message = match intent {
                Intent::Proxy(group, node) => format!("无法切换到「{group} / {node}」。{error}"),
                Intent::Mode(_) => format!("无法切换代理模式。{error}"),
                Intent::Profile(_) => format!("无法切换订阅。{error}"),
                Intent::Download | Intent::Update(..) => format!("下载配置失败。{error}"),
                _ => error,
            };
            let target = if from_form {
                f.form_notice
            } else {
                self.notice
            };
            target.set(Some((true, message)));
            return;
        }
        match intent {
            Intent::Save | Intent::Download => {
                if from_form {
                    self.close()
                }
                self.notice.set(Some((
                    false,
                    if matches!(intent, Intent::Download) {
                        "已下载并保存配置"
                    } else {
                        "已保存"
                    }
                    .into(),
                )));
            }
            Intent::Update(..) => self.notice.set(Some((false, "已更新配置".into()))),
            Intent::Profile(id) => {
                let name = self.config().and_then(|c| {
                    c.item(Kind::Profile, &id)
                        .ok()
                        .map(|item| string(item, "name").to_owned())
                });
                self.notice.set(Some((
                    false,
                    name.map_or_else(|| "已切换订阅".into(), |name| format!("已切换至「{name}」")),
                )));
            }
            Intent::Remove(name) => {
                let revision = self
                    .status
                    .with_untracked(|st| st.as_ref().map(|s| s.revision));
                f.removal.set(revision.map(|rev| (rev, name)));
                self.notice.set(None);
            }
            Intent::Restore => self
                .notice
                .set(Some((false, "已恢复配置和关联关系".into()))),
            _ => {}
        }
    }

    pub fn saving(self) -> bool {
        self.feedback.submitting.get().is_some()
    }

    pub fn mode_is(self, key: &str) -> bool {
        self.feedback
            .find(|intent| match intent {
                Intent::Mode(mode) => Some(mode == key),
                _ => None,
            })
            .unwrap_or_else(|| self.config().is_some_and(|c| c.control["mode"] == key))
    }

    pub fn clear_logs(self) {
        self.logs.update(|lines| {
            if !lines.is_empty() {
                self.feedback.cleared.replace(std::mem::take(lines));
                self.feedback.can_restore_logs.set(true);
            }
        })
    }

    pub fn can_undo(self) -> bool {
        self.feedback.can_restore_logs.get() || self.feedback.removal.with(Option::is_some)
    }

    pub fn undo(self) {
        let f = self.feedback;
        if f.can_restore_logs.get_untracked() {
            let mut previous = f.cleared.replace(VecDeque::new());
            self.logs.update(|logs| {
                logs.append(&mut previous);
                logs.truncate(LOG_HISTORY);
            });
            f.can_restore_logs.set(false);
        } else if let Some((revision, _)) = f.removal.get_untracked() {
            self.send(Action::UndoRemoval(revision));
        }
    }

    pub fn forget(self) {
        let f = self.feedback;
        if f.can_restore_logs.get_untracked() {
            f.cleared.replace(VecDeque::new());
            f.can_restore_logs.set(false);
        } else if let Some((revision, _)) = f.removal.get_untracked() {
            f.removal.set(None);
            self.send(Action::ForgetRemoval(revision));
        }
    }
}
