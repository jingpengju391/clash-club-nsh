use super::*;
use crate::engine::{
    api::{Connections, Proxies, Rule, Speed, Summary},
    events::{Editor, Event, Log, Provider, Status},
    service::Client,
    update::State as UpdateState,
    usage::{Dimension, Range, Report},
};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    sync::Arc,
};

#[derive(Clone)]
pub(super) enum Panel {
    Add(Kind),
    Aggregate(Option<String>),
    Edit(Editor),
    Rename(Kind, String),
    Source(Kind, String),
    WireGuard,
    Local(Arc<crate::config::local::List>),
    Confirm {
        title: String,
        message: String,
        action: Action,
    },
    Detail(String, String),
    WebDav,
}

#[derive(Clone, Copy)]
pub(crate) struct State {
    pub client: Stored<Option<Client>>,
    pub page: Signal<Page>,
    pub open: Signal<bool>,
    pub minimized: Signal<bool>,
    pub focus: Signal<bool>,
    pub pinned: Signal<bool>,
    pub counts: Signal<(Option<usize>, Option<usize>)>,
    pub(super) panel: Signal<Option<Panel>>,
    pub status: Signal<Option<Status>>,
    pub app_update: Signal<UpdateState>,
    pub approval: Signal<Option<(u64, String)>>,
    pub offline: Signal<bool>,
    pub busy: Signal<bool>,
    quitting: Signal<bool>,
    pub notice: Signal<Option<(bool, String)>>,
    pub speed: Signal<Speed>,
    pub summary: Signal<Summary>,
    pub history: Signal<VecDeque<Speed>>,
    pub groups: Signal<Arc<Proxies>>,
    pub delays: Signal<HashMap<String, u32>>,
    pub expanded: Signal<Option<BTreeSet<String>>>,
    pub show_hidden: Signal<bool>,
    pub testing: Signal<bool>,
    pub rules: Signal<Arc<Vec<Rule>>>,
    pub providers: Signal<Arc<Vec<Provider>>>,
    pub connections: Signal<Arc<Connections>>,
    pub logs: Signal<VecDeque<Log>>,
    pub report: Signal<Arc<Report>>,
    pub range: Signal<Range>,
    pub dimension: Signal<Dimension>,
    pub dns_result: Signal<String>,
    pub name: Signal<String>,
    pub draft: Signal<String>,
    pub global: Signal<bool>,
    pub attached: Signal<bool>,
    pub manual: Signal<bool>,
    pub filter: Signal<String>,
    pub paused: Signal<bool>,
    pub tray_speed: Signal<bool>,
}

pub(super) fn live<T: 'static>(value: T) -> Signal<T> {
    signal_with(value, SignalEquals::Never)
}

impl State {
    pub fn new() -> Self {
        Self {
            client: stored(None),
            page: signal(Page::Overview),
            open: signal(true),
            minimized: signal(false),
            focus: signal(false),
            pinned: signal(false),
            counts: signal((None, None)),
            panel: live(None),
            status: live(None),
            app_update: signal(UpdateState::Idle),
            approval: signal(None),
            offline: signal(false),
            busy: signal(false),
            quitting: signal(false),
            notice: signal(None),
            speed: live(Speed::default()),
            summary: signal(Summary::default()),
            history: live(VecDeque::new()),
            groups: live(Arc::default()),
            delays: signal(HashMap::new()),
            expanded: signal(None),
            show_hidden: signal(false),
            testing: signal(false),
            rules: live(Arc::default()),
            providers: live(Arc::default()),
            connections: live(Arc::default()),
            logs: live(VecDeque::new()),
            report: live(Arc::default()),
            range: signal(Range::Day),
            dimension: signal(Dimension::Host),
            dns_result: signal(String::new()),
            name: signal(String::new()),
            draft: signal(String::new()),
            global: signal(false),
            attached: signal(false),
            manual: signal(false),
            filter: signal(String::new()),
            paused: signal(false),
            tray_speed: signal(false),
        }
    }
    // Normal app quits must finish cleanup before NSH's short termination grace period.
    pub fn quit(self) {
        self.exit(false);
    }
    fn exit(self, restart: bool) {
        if self.quitting.get_untracked() {
            return;
        }
        self.quitting.set(true);
        self.busy.set(true);
        self.notify(if restart {
            "更新已安装，正在重启…"
        } else {
            "正在停止内核并保存数据…"
        });
        let client = self.client.get();
        spawn(async move {
            if let Some(client) = client {
                client.shutdown().await;
            }
            if restart {
                nsh_core::element::desktop::restart()
            } else {
                quit()
            }
        });
    }
    pub fn show(self) {
        self.focus.set(true);
        self.open.set(true);
    }
    pub fn goto(self, page: Page) {
        if page == self.page.get_untracked() {
            return;
        }
        self.filter.set(String::new());
        self.discard_page_data();
        self.page.set(page);
    }

    pub fn discard_page_data(self) {
        self.paused.set(false);
        match self.page.get_untracked() {
            Page::Connections => self.connections.set(Arc::default()),
            Page::Rules => self.rules.set(Arc::default()),
            Page::Logs => self.logs.set(VecDeque::new()),
            Page::Proxies => self.groups.set(Arc::default()),
            Page::Providers => self.providers.set(Arc::default()),
            Page::Traffic => self.report.set(Arc::default()),
            _ => {}
        }
    }

    pub fn send(self, action: Action) {
        if self.quitting.get_untracked() {
            return;
        }
        if let Some(c) = self.client.get() {
            let testing = matches!(&action, Action::Delay(_));
            if let Err(e) = c.send(action) {
                self.error(e.to_string())
            } else if testing {
                self.testing.set(true)
            }
        } else {
            self.error("后台服务没有启动".into())
        }
    }
    pub(super) fn change(self, change: Change) {
        self.send(Action::Change(change))
    }
    pub fn error(self, msg: String) {
        self.notice.set(Some((true, msg)))
    }
    pub fn notify(self, msg: impl Into<String>) {
        self.notice.set(Some((false, msg.into())))
    }
    pub fn running(self) -> bool {
        self.status
            .with(|s| s.as_ref().is_some_and(|s| s.pid.is_some()))
    }
    pub fn system_proxy(self) -> bool {
        self.status
            .with(|s| s.as_ref().is_some_and(|s| s.system_proxy))
    }
    pub fn config(self) -> Option<Arc<Catalog>> {
        self.status.with(|s| s.as_ref().map(|s| s.config.clone()))
    }
    pub fn tun(self) -> bool {
        self.config()
            .is_some_and(|c| c.control["tun"]["enable"] == true)
    }
    pub fn start_stop(self) {
        if !self.running() && !self.config().is_some_and(|c| c.has_profile()) {
            self.goto(Page::Profiles);
            self.show();
            self.notify("请先添加并选中订阅，再启动内核");
            return;
        }
        self.send(if self.running() {
            Action::Stop
        } else {
            Action::Start
        })
    }
    pub fn set_mode(self, mode: &str) {
        self.change(Change::Set(json!({"mode":mode})))
    }
    pub fn confirm(self, title: impl Into<String>, message: impl Into<String>, action: Action) {
        self.panel.set(Some(Panel::Confirm {
            title: title.into(),
            message: message.into(),
            action,
        }));
    }
    pub fn close(self) {
        self.panel.set(None);
        self.name.set(String::new());
        self.draft.set(String::new());
        self.global.set(false);
        self.attached.set(false);
        self.manual.set(false);
    }
    pub fn add(self, kind: Kind) {
        self.close();
        self.panel.set(Some(Panel::Add(kind)));
    }
    pub fn wg(self) {
        self.close();
        self.attached.set(
            self.config()
                .is_some_and(|c| !c.current().is_empty() && c.current() != "default"),
        );
        self.panel.set(Some(Panel::WireGuard));
    }
    pub fn receive(self, event: Event) {
        match event {
            Event::AppUpdate(state) => {
                if let UpdateState::Available { tag, .. } | UpdateState::Manual { tag, .. } = &state
                    && self.page.get_untracked() != Page::Settings
                    && self.notice.with_untracked(Option::is_none)
                {
                    self.notify(format!("发现新版本 {tag}，请到「应用设置 → 软件更新」查看"));
                }
                self.app_update.set(state);
            }
            Event::RestartApp => self.exit(true),
            Event::Approval(request) => {
                if request.is_some() {
                    self.show();
                }
                self.approval.set(request)
            }
            Event::Ready(status) => {
                // Keep the setup view until the core is ready. A refresh or
                // a restart must not pull users away from another page.
                if status.pid.is_some()
                    && self
                        .status
                        .with_untracked(|v| v.as_ref().is_none_or(|old| old.pid.is_none()))
                    && self.page.get_untracked() == Page::Overview
                    && self.panel.with_untracked(Option::is_none)
                {
                    self.goto(Page::Proxies);
                }
                if self.status.with_untracked(|v| {
                    v.as_ref().is_none_or(|old| {
                        old.pid != status.pid || old.config.current() != status.config.current()
                    })
                }) {
                    self.counts.set((None, None));
                    self.expanded.set(None);
                    self.show_hidden.set(false);
                    self.delays.set(HashMap::new());
                }
                if status.pid.is_none() {
                    self.speed.set(Speed::default());
                    self.summary.set(Summary::default());
                    self.connections.set(Arc::default());
                    self.groups.set(Arc::default());
                    self.rules.set(Arc::default());
                    self.providers.set(Arc::default());
                    self.history.set(VecDeque::new());
                    self.testing.set(false);
                }
                self.tray_speed.set(status.config.app["traySpeed"] == true);
                let theme = string(&status.config.app, "appTheme");
                set_color_scheme(match theme {
                    "dark" => Appearance::Dark,
                    "light" => Appearance::Light,
                    _ => Appearance::System,
                });
                self.status.set(Some(status));
            }
            Event::Speed(speed) => {
                self.speed.set(speed);
                self.history.update(|v| {
                    if v.len() >= 60 {
                        v.pop_front();
                    }
                    v.push_back(speed);
                })
            }
            Event::Summary(summary) => self.summary.set(summary),
            Event::Proxies(groups) => {
                let names = groups.visible_groups(self.show_hidden.get_untracked());
                self.counts.update(|counts| counts.0 = Some(names.len()));
                if self.expanded.with_untracked(Option::is_none)
                    && let Some(first) = names.first()
                {
                    self.expanded.set(Some(BTreeSet::from([first.clone()])));
                }
                self.groups.set(groups);
            }
            Event::Connections(snapshot) => {
                self.summary.set(Summary::from(snapshot.as_ref()));
                if self.page.get_untracked() == Page::Connections
                    && self.open.get_untracked()
                    && !self.minimized.get_untracked()
                    && !self.paused.get_untracked()
                {
                    self.connections.set(snapshot)
                }
            }
            Event::Log(log) => {
                if !self.paused.get_untracked() {
                    self.logs.update(|list| {
                        if list.len() >= 600 {
                            list.pop_back();
                        }
                        list.push_front(log)
                    })
                }
            }
            Event::Rules(rules) => {
                self.counts.update(|counts| counts.1 = Some(rules.len()));
                self.rules.set(rules);
            }
            Event::Providers(providers) => self.providers.set(providers),
            Event::Delay(name, ms) => self.delays.update(|d| {
                d.insert(name, ms);
            }),
            Event::DelaysDone => self.testing.set(false),
            Event::Usage(report) => self.report.set(report),
            Event::DnsResult(text) => self.dns_result.set(text),
            Event::Failure(e) => {
                self.testing.set(false);
                self.error(e)
            }
            Event::Notice(info) => self.notify(info),
            Event::Busy(flag) => self.busy.set(flag),
            Event::Fetched(kind) => {
                if self
                    .panel
                    .with_untracked(|v| matches!(v,Some(Panel::Add(k)) if *k==kind))
                {
                    self.close()
                }
            }
            Event::Saved => {
                self.close();
                self.notify("已保存")
            }
            Event::Qr(text) => {
                if self
                    .panel
                    .with_untracked(|p| matches!(p, Some(Panel::WireGuard)))
                {
                    self.manual.set(false);
                    self.draft.set(text);
                    self.notify("已识别二维码，请核对后导入");
                }
            }
            Event::Local(list) => {
                self.panel.set(Some(Panel::Local(list)));
            }
            Event::Editor(mut editor) => {
                self.close();
                self.draft.set(std::mem::take(&mut editor.text));
                self.panel.set(Some(Panel::Edit(editor)));
            }
            Event::Exited => {
                self.client.replace(None);
                if !self.quitting.get_untracked() {
                    self.offline.set(true);
                    self.busy.set(false);
                }
            }
        }
    }
}
