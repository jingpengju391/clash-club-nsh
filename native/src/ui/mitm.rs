use super::*;
mod capture;
use crate::engine::{mitm::Request, tools::Tool};

fn action(request: Request) -> Action {
    Action::Tool(Tool::Mitm(request))
}

fn modules(s: State, offset: Signal<usize>) -> View {
    let Some(list) = s.modules.get() else {
        return view();
    };
    let count = list.rows.len();
    if count == 0 {
        return view().child(secondary("运行配置没有加载模块。"));
    }
    let mut body = view().gap_2();
    if list.requested {
        body = body.child(secondary(
            "已提交刷新请求。下载在后台进行，可再次查看模块状态。",
        ));
    }
    const PAGE: usize = 6;
    let start = offset.get().min(count.saturating_sub(1) / PAGE * PAGE);
    let end = (start + PAGE).min(count);
    for m in &list.rows[start..end] {
        let mut line = row().flex_wrap().child(
            view()
                .flex_1()
                .min_w(px(180.))
                .child(label(m.label.clone()).truncate())
                .child(secondary(m.summary.clone())),
        );
        if let Some(target) = m.refresh.clone() {
            let name = m.label.clone();
            line = line.child(button("刷新资源", move || {
                let message = format!(
                    "内核将重新请求「{name}」在本机配置的资源，更新内容可能改变规则或脚本。仅刷新可信模块。"
                );
                s.confirm("刷新模块资源", message, action(Request::Fetch(target.clone())))
            }));
        }
        body = body.child(line);
    }
    if count > PAGE {
        body = body.child(
            row()
                .child(
                    button("上一页", move || offset.set(start.saturating_sub(PAGE)))
                        .disabled(move || start == 0),
                )
                .child(secondary(format!("{}–{} / {count}", start + 1, end)))
                .child(button("下一页", move || offset.set(end)).disabled(move || end >= count)),
        );
    }
    body
}

pub(super) fn confirm_script(s: State, review: crate::engine::mitm::Review) {
    s.confirm(
        "试运行本机脚本",
        review.description(),
        action(Request::RunScript(review)),
    )
}

fn script_test(s: State) -> View {
    let name = signal(String::new());
    let check = button("核对脚本", move || {
        s.send(action(Request::ReviewScript(
            name.get_untracked().trim().to_owned(),
        )))
    })
    .disabled(move || name.with(|n| n.trim().is_empty()));
    row()
        .flex_wrap()
        .child(
            field("本机脚本", "mitm.script 中的任务名称", name, false)
                .flex_1()
                .min_w(px(160.)),
        )
        .child(check)
}

fn certificates(s: State) -> View {
    use crate::engine::mitm::Certificate;
    let request = move |op| action(Request::Certificate(op));
    let create = button("创建本机 CA", move || {
        let note = "证书和私钥将保存在当前内核工作目录，已有文件会阻止创建。不会修改系统信任。";
        s.confirm("创建本机 CA", note, request(Certificate::Create))
    });
    let export = button("导出公开 CA", move || {
        library::save_as(s, "concord-ca.crt", move |path| {
            if s.viewing(Page::Core) && s.running() {
                s.send(request(Certificate::Export(path)))
            }
        })
    });
    let check = button("本机签发自检", move || {
        let note = "将用已有 CA 为 localhost 签发测试证书，仅显示指纹，不发送网络请求。";
        s.confirm("本机签发自检", note, request(Certificate::TestLocalhost))
    });
    row()
        .flex_wrap()
        .child(button("查看 CA 信息", move || {
            s.send(request(Certificate::Info))
        }))
        .child(create)
        .child(export)
        .child(check)
}

pub(super) fn settings(s: State) -> View {
    let offset = signal(0usize);
    let pick = move |module| {
        let title = if module {
            "解析本地模块"
        } else {
            "检查 MITM 配置"
        };
        library::pick(s, title, false, move |path| {
            if s.viewing(Page::Core) {
                let request = if module {
                    Request::ReadModule(path)
                } else {
                    Request::Validate(path)
                };
                s.send(action(request));
            }
        })
    };
    section("HTTP 与 HTTPS 诊断")
        .child(secondary(
            "离线检查本地文件，不启用拦截。运行模块来自本机内核 YAML 的 mitm 段。",
        ))
        .child(
            row()
                .flex_wrap()
                .child(button("检查 MITM 配置", move || pick(false)))
                .child(button("解析本地模块", move || pick(true)))
                .child(when(
                    move || s.running(),
                    move || {
                        button("查看模块状态", move || {
                            s.send(action(Request::Modules))
                        })
                    },
                )),
        )
        .child(dynamic_view(move || modules(s, offset)))
        .child(when(move || s.running(), move || certificates(s)))
        .child(when(move || s.running(), move || script_test(s)))
        .child(capture::controls(s))
}
