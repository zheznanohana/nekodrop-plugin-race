// SPDX-License-Identifier: GPL-2.0-only
//! The worker owns the routes, widgets, score selection and publication lifecycle.
use super::*;

const PROTOCOLS: [(&str, &str); 7] = [
    ("airdrop", "AirDrop"),
    ("localsend", "LocalSend"),
    ("quickshare", "Quick Share"),
    ("mta", "OPPO 互传"),
    ("xiaomi", "小米扫码"),
    ("xiaomi-lyra", "小米 Lyra"),
    ("huaweishare", "华为分享"),
];
fn native(id: &str, label: &str) -> V {
    json!({"id":id,"label":label,"native":id})
}
fn action(id: &str, label: &str) -> V {
    json!({"id":id,"label":label})
}
fn primary(mut b: V) -> V {
    b["primary"] = json!(true);
    b
}
fn row(title: &str, hint: &str, buttons: Vec<V>) -> V {
    json!({"title":title,"hint":hint,"buttons":buttons})
}
fn group(title: &str, rows: Vec<V>) -> V {
    json!({"title":title,"rows":rows})
}
fn proto(v: &V) -> &'static str {
    PROTOCOLS.iter().find(|(k, _)| v == *k).map_or("—", |p| p.1)
}
fn transport(proof: &V) -> String {
    let name = proto(&proof["protocol"]);
    match proof["mode"].as_str() {
        Some("concurrent") => format!("{name} · 同时"),
        Some("ondemand") => format!("{name} · 按需"),
        _ => name.to_owned(),
    }
}
fn status(r: &V) -> &'static str {
    if r["removed"] == true {
        "已撤回"
    } else if r["shared"] == true {
        "已上传成绩与配置"
    } else if r["published"] == true {
        "已上传成绩 · 未附配置"
    } else {
        "仅保存在本机"
    }
}
fn score(r: &V) -> String {
    let p = &r["proof"];
    let dir = if p["dir"] == 0 { "发送" } else { "接收" };
    let mbps = 1e9 / p["us"].as_f64().unwrap_or(1.).max(1.);
    let peak = measure::peak(p)
        .map(|v| format!("{v:.2}"))
        .unwrap_or_else(|| "—".to_owned());
    format!("{dir} · 峰值 {peak} / 平均 {mbps:.2} MB/s")
}
impl Session {
    pub(super) fn page(&self) -> V {
        let auth = !self.account.is_null();
        let active = !self.active.is_null();
        let route = if !auth {
            "login"
        } else if active {
            "active"
        } else {
            self.route
        };
        let mut groups = vec![];
        if !auth {
            if let Some(code) = self.pair["code"].as_str() {
                groups.push(group(
                    "连接 GitHub",
                    vec![
                        row(
                            &format!("设备码  {code}"),
                            "在 GitHub 输入设备码，授权后自动返回。",
                            vec![primary(native("device", "复制并打开"))],
                        ),
                        row("等待授权", "", vec![native("cancel", "取消")]),
                    ],
                ));
            } else {
                groups.push(group(
                    "",
                    vec![row(
                        "连接 GitHub",
                        "登录后可参加竞速。成绩和配置由你决定是否公开。",
                        vec![primary(native("login", "GitHub 登录"))],
                    )],
                ));
            }
        } else if active {
            groups.push(group(
                "",
                vec![row(
                    "本轮进行中",
                    "回到主页完成传输。",
                    vec![native("cancel", "取消本轮")],
                )],
            ));
        } else {
            let mut nav = vec![];
            if route == "home" {
                nav.push(action("history", "我的成绩"))
            } else {
                if route == "result" {
                    nav.push(action("history", "我的成绩"))
                }
                nav.push(action("home", "返回竞速"));
            }
            if route == "home" {
                nav.push(native("logout", "退出登录"));
            }
            groups.push(group(
                "",
                vec![row(
                    &format!("@{}", strv(&self.account, "login")),
                    &format!("GitHub · 本机共 {} 条成绩", self.list.len()),
                    nav,
                )],
            ));
        }
        if route == "history" {
            let start = self.index / 5 * 5;
            let mut rows = vec![];
            for (i, r) in self.list.iter().enumerate().skip(start).take(5) {
                let p = &r["proof"];
                let hint = format!("{} · {} · {}", transport(p), strv(p, "card"), status(r));
                rows.push(row(
                    &score(r),
                    &hint,
                    vec![action(&format!("show.{i}"), "查看详情")],
                ));
            }
            if rows.is_empty() {
                rows.push(row(
                    "还没有成绩",
                    "完成一次发送或接收后，成绩会出现在这里。",
                    vec![],
                ));
            }
            if self.list.len() > 5 {
                let mut nav = vec![];
                if start > 0 {
                    nav.push(action("previous", "上一页"))
                }
                if start + 5 < self.list.len() {
                    nav.push(action("next", "下一页"))
                }
                rows.push(row(
                    &format!("第 {} / {} 页", start / 5 + 1, self.list.len().div_ceil(5)),
                    "",
                    nav,
                ));
            }
            groups.push(group("我的成绩", rows));
        } else if route == "result" {
            if let Some(r) = self.list.get(self.index) {
                let p = &r["proof"];
                let mut rows = vec![
                    json!({"kind":"metric","title":score(r),"hint":format!("{} · {} · 1 GB · 单端核验",transport(p),strv(p,"card"))}),
                ];
                let published = r["published"] == true;
                if r["removed"] != true {
                    if r["shared"] == true {
                        rows.push(row(
                            "调优配置已公开",
                            "撤回配置后仍保留成绩。",
                            vec![native("withdraw", "撤回配置")],
                        ));
                    } else {
                        rows.push(json!({"kind":"checkbox","native":"profile","bind":"profile","id":"profile","checked":false,
               "title":if published{"补传本轮调优配置"}else{"同时上传本轮调优配置"},
               "hint":"包含各协议缓冲、并发参数和无线选项。勾选后预览，点击上传才会公开。"}));
                        if published {
                            rows.push(row(
                                "上传配置",
                                "为这条成绩附加 .nekotune，不重复计分。",
                                vec![primary(native("share", "上传配置"))],
                            ));
                        } else {
                            let mut b = primary(native("submit", "上传成绩"));
                            b["withProfile"] = json!("上传成绩和配置");
                            rows.push(row(
                                "上传到竞速榜",
                                "提交成绩、轨迹与核验摘要，不附网卡计数原值。",
                                vec![b],
                            ));
                        }
                    }
                    if published {
                        rows.push(row(
                            "榜单成绩",
                            "撤回后只保留本机记录。",
                            vec![native("remove", "撤回成绩")],
                        ))
                    }
                }
                rows.push(row(
                    "分享卡片",
                    "保存 PNG 图片，不会上传。",
                    vec![native("poster", "保存图片")],
                ));
                rows.push(row(
                    "本机记录",
                    strv(p, "run").get(..16).unwrap_or(""),
                    vec![action(
                        "local",
                        if !published && r["removed"] != true {
                            "仅保存在本机"
                        } else {
                            "完成"
                        },
                    )],
                ));
                groups.push(group(status(r), rows));
            }
        } else if route == "home" || route == "login" {
            let mut card = row("本机网卡", "等待网卡信息", vec![]);
            card["bind"] = json!("card");
            let mut file = row(
                "竞速文件",
                "1 GB · 开始和结束时核对网卡字节增量，只保留核对结果。",
                vec![native("generate", "生成竞速文件")],
            );
            file["bind"] = json!("file");
            let mut folder = row("保存位置", "", vec![native("folder", "选择文件夹")]);
            folder["bind"] = json!("folder");
            groups.push(group("本轮设备", vec![card, file, folder]));
            let buttons = PROTOCOLS
                .iter()
                .map(|(id, label)| json!({"id":id,"native":"protocol","label":label}))
                .collect::<Vec<_>>();
            groups.push(group(
                "竞速协议",
                vec![
                    json!({"kind":"grid","columns":3,"buttons":buttons}),
                    row(
                        "选择本轮使用的协议",
                        "小米扫码仅支持接收；小米 Lyra 支持收发。灰色协议可在设置中启用。",
                        vec![],
                    ),
                ],
            ));
            if auth {
                let mut tx = primary(native("arm", "去发送"));
                tx["id"] = json!("tx");
                tx["dir"] = json!(0);
                let mut rx = primary(native("arm", "去接收"));
                rx["id"] = json!("rx");
                rx["dir"] = json!(1);
                groups.push(group(
                    "选择竞速方向",
                    vec![
                        row("发送", "回到主页，点击附近设备发送竞速文件。", vec![tx]),
                        row(
                            "接收",
                            "先将样本交给对端，选择接收后让对端原样发回。",
                            vec![rx],
                        ),
                    ],
                ));
            }
        }
        json!({"schema":"nekopage/1","icon":"speed","route":route,"sections":groups,"footer":native("board","打开榜单")})
    }
    pub(super) fn navigate(&mut self, m: &V) -> bool {
        if m["source"] != "page"
            || self.account.is_null()
            || !self.active.is_null()
            || m["route"] != self.route
        {
            return false;
        }
        let id = strv(m, "id");
        match id {
            "history" => {
                if self.route != "result" {
                    self.index = 0
                }
                self.route = "history";
            }
            "home" | "local" => self.route = "home",
            "previous" if self.route == "history" => {
                self.index = (self.index / 5).saturating_sub(1) * 5
            }
            "next" if self.route == "history" && (self.index / 5 + 1) * 5 < self.list.len() => {
                self.index = (self.index / 5 + 1) * 5
            }
            _ if self.route == "history" => {
                let Some(i) = id
                    .strip_prefix("show.")
                    .and_then(|s| s.parse::<usize>().ok())
                else {
                    return false;
                };
                if i >= self.list.len() || i / 5 != self.index / 5 {
                    return false;
                }
                self.index = i;
                self.route = "result";
            }
            _ => return false,
        }
        self.notice.clear();
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_is_a_screen_and_actions_are_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(dir.path().to_owned()).unwrap();
        assert_eq!(s.page()["footer"]["native"], "board");
        s.account = json!({"login":"demo","player":"player"});
        assert_eq!(
            s.page()["sections"][2]["rows"][0]["buttons"]
                .as_array()
                .unwrap()
                .len(),
            7
        );
        let ev = |route: &str, id: &str| json!({"source":"page","id":id,"route":route});
        assert!(s.navigate(&ev("home", "history")));
        assert_eq!(s.page()["route"], "history");
        assert!(!s.navigate(&ev("history", "show.0")));
        s.list = vec![
            json!({"published":true,"shared":false,"proof":{"us":10000000,"dir":1,"protocol":"airdrop"}});
            7
        ];
        assert!(!s.navigate(&ev("history", "show.6")));
        assert!(s.navigate(&ev("history", "next")));
        assert!(s.navigate(&ev("history", "show.6")));
        let page = s.page();
        assert_eq!(page["route"], "result");
        assert_eq!(page["sections"][1]["rows"][1]["kind"], "checkbox");
        assert_eq!(page["sections"][1]["rows"][1]["checked"], false);
        assert_eq!(
            page["sections"][1]["rows"][2]["buttons"][0]["native"],
            "share"
        );
        assert!(!s.navigate(&ev("result", "share")));
        assert!(s.navigate(&ev("result", "history")));
        assert_eq!(s.index, 6);
    }
}
