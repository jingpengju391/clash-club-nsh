use super::*;
use crate::engine::mitm::capture::{Command, Query, Report};

fn confirm(s: State, target: u16) {
    let message = format!(
        "仅限你有权调试的 http://localhost:{target}，请使用无敏感数据的请求。\n\
        独立内核将在本机监听临时端口，内存中最多保留 64 条、共 2 MiB。\n\
        离开本页或两分钟后结束并清理。"
    );
    s.confirm(
        "记录本机 HTTP 测试",
        message,
        Action::LocalHttp(Command::Start(target)),
    );
}

fn start(s: State, port: Signal<String>) -> View {
    let target = move || port.with(|p| p.trim().parse::<u16>().ok().filter(|n| *n > 0));
    let button = button("开始回环测试", move || {
        if let Some(n) = target() {
            confirm(s, n);
        }
    })
    .disabled(move || target().is_none());
    row()
        .flex_wrap()
        .child(
            field("本机 HTTP 服务端口", "1 至 65535", port, false)
                .flex_1()
                .min_w(px(132.)),
        )
        .child(button)
}

fn live(s: State, report: &Report) -> View {
    let id = report.id;
    let send = move |query| s.send(Action::LocalHttp(Command::Read(id, query)));
    let page = move |before, errors| send(Query::Page { before, errors });
    let status = format!(
        "仅将测试客户端的 HTTP 代理设为 127.0.0.1:{}，允许代理本机请求，访问 http://localhost:{}。{} 自动结束。",
        report.port, report.target, report.until
    );
    let mut bar = row()
        .flex_wrap()
        .child(button("查看最新", move || page(None, false)))
        .child(button("仅查看异常", move || page(None, true)));
    if let Some(next) = report.next {
        let errors = report.errors;
        bar = bar.child(button("更早记录", move || page(Some(next), errors)));
    }
    bar = bar.child(button("结束并清理", move || {
        s.send(Action::LocalHttp(Command::Stop))
    }));
    let mut body = view()
        .gap_2()
        .child(secondary(status))
        .child(bar)
        .child(label(report.title.clone()));
    if !report.note.is_empty() {
        body = body.child(secondary(report.note.clone()));
    }
    for entry in &report.rows {
        let record = entry.id;
        let mut line = row()
            .flex_wrap()
            .child(secondary(entry.summary.clone()).flex_1().min_w(px(170.)))
            .child(button("时序", move || send(Query::Detail(record))));
        if let Some(c) = entry.connection {
            line = line.child(button("同一连接", move || send(Query::Connection(c))));
        }
        let inspect = button("正文统计", move || {
            let message = format!(
                "读取回环记录 #{record} 的请求和响应正文，各限 64 KiB。仅显示字节数、编码与截断情况，不显示或导出内容。"
            );
            s.confirm(
                "检查测试正文",
                message,
                Action::LocalHttp(Command::Read(id, Query::Bodies(record))),
            );
        });
        body = body.child(line.child(inspect));
    }
    body
}

pub(super) fn controls(s: State) -> View {
    let port = signal(String::new());
    dynamic_view(move || match s.http_test.get() {
        Some(report) => live(s, &report),
        None => start(s, port),
    })
}
