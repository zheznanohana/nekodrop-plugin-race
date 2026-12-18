// SPDX-License-Identifier: GPL-2.0-only
//! NPP v3 integration. Runs only inside the user's plugin AppContainer.
// No sample paths, peer names, GitHub access tokens or raw engine logs enter this process.
mod measure;
mod poster;
mod ui;
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use reqwest::blocking::Client;
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn strv<'a>(v: &'a V, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn hash(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
const SAMPLE_BYTES: u64 = 1_000_000_000;

// Match the board's evidence rules before signing a local score. Only file bytes
// belong in the trace; archive progress cannot be repaired by clamping it here.
fn verify_trace(m: &V) -> Result<()> {
    let trace = m["trace"].as_array().ok_or("缺少竞速进度记录")?;
    if !(4..=14).contains(&trace.len()) {
        return Err("竞速进度记录不完整".into());
    }
    let mut last = (0, 0);
    for (i, event) in trace.iter().enumerate() {
        let expected = match i {
            0 => "armed",
            1 => "bound",
            2 => "start",
            _ if i + 1 == trace.len() => "done",
            _ => "progress",
        };
        let Some([kind, bytes, time]) = event.as_array().map(Vec::as_slice) else {
            return Err("竞速进度记录格式错误".into());
        };
        let n = bytes.as_u64().ok_or("缺少文件字节数")?;
        let t = time.as_u64().ok_or("缺少计时数据")?;
        if kind != expected || (i < 3 && (n, t) != (0, 0)) || t < last.1 {
            return Err("竞速事件顺序或计时异常，请重新测试".into());
        }
        if n < last.0 || n > SAMPLE_BYTES || (expected == "progress" && n == last.0) {
            return Err(format!(
                "竞速文件进度异常：上次 {} 字节，本次 {n} 字节，请重新测试",
                last.0
            )
            .into());
        }
        if expected == "progress" && (t == 0 || n / 100_000_000 <= last.0 / 100_000_000) {
            return Err("竞速进度采样与文件区间不符".into());
        }
        last = (n, t);
    }
    if last.0 != SAMPLE_BYTES || m["us"] != last.1 {
        return Err("竞速完成记录与文件大小或耗时不符，请重新测试".into());
    }
    let chain = hash(&json!([m["run"], m["transfer"], trace]).to_string());
    if m["chain"] != chain {
        return Err("竞速进度校验失败，请重新测试".into());
    }
    Ok(())
}

fn read(p: &Path) -> V {
    fs::read(p)
        .ok()
        .and_then(|t| serde_json::from_slice(&t).ok())
        .unwrap_or_default()
}
fn save(p: &Path, v: &V) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(p.parent().ok_or("目录无效")?)?;
    serde_json::to_writer(&mut tmp, v)?;
    tmp.as_file().sync_all()?;
    tmp.persist(p)?;
    Ok(())
}
struct Session {
    dir: PathBuf,
    client: Client,
    secret: SigningKey,
    account: V,
    pair: V,
    next: Instant,
    active: V,
    round: Option<measure::Round>,
    list: Vec<V>,
    seq: u64,
    index: usize,
    notice: String,
    route: &'static str,
}
impl Session {
    fn new(dir: PathBuf) -> Result<Self> {
        let auth = read(&dir.join("session.json"));
        let secret = hex::decode(strv(&auth, "secret"))
            .ok()
            .and_then(|k| SigningKey::from_slice(&k).ok())
            .unwrap_or_else(|| SigningKey::random(&mut rand::rngs::OsRng));
        let mut this = Self {
            dir,
            client: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(18))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            secret,
            account: auth["account"].clone(),
            pair: V::Null,
            next: Instant::now(),
            active: V::Null,
            round: None,
            list: vec![],
            seq: 0,
            index: 0,
            notice: String::new(),
            route: "home",
        };
        this.load();
        Ok(this)
    }
    fn history(&self) -> PathBuf {
        self.dir.join(format!(
            "results-{}.json",
            hash(strv(&self.account, "player"))
        ))
    }
    fn load(&mut self) {
        self.list = if self.account.is_null() {
            vec![]
        } else {
            read(&self.history())
                .as_array()
                .cloned()
                .unwrap_or_default()
        };
        self.route = "home";
        self.index = 0
    }
    fn persist(&self) -> Result<()> {
        save(&self.history(), &json!(self.list))
    }
    fn signout(&mut self) -> Result<()> {
        self.pair = V::Null;
        self.round = None;
        self.active = V::Null;
        self.account = V::Null;
        self.load();
        save(&self.dir.join("session.json"), &V::Null)
    }
    fn post(&mut self, op: &str, data: V) -> Result<V> {
        let mut r = self
            .client
            .post(format!("https://nekodrop.studiozhe.com/api/race/{op}"))
            .json(&data);
        if let Some(token) = self.account["token"].as_str() {
            r = r.bearer_auth(token)
        }
        let r = r.send().map_err(|_| "无法连接竞速服务，请检查网络后重试")?;
        let status = r.status();
        let v: V = r.json().map_err(|_| "服务暂不可用")?;
        if !status.is_success() {
            if status.as_u16() == 401 {
                self.signout()?
            }
            return Err(match strv(&v, "error") {
                "login" | "denied" => "请重新登录 GitHub",
                "expired" => "本轮凭证已过期",
                "setup" | "device" => "GitHub 登录暂不可用",
                "duplicate" => "本轮已经提交或撤回",
                "signature" | "invalid" | "time" => "成绩核验未通过",
                _ => "服务暂不可用，请稍后重试",
            }
            .into());
        }
        Ok(v)
    }
    fn view(&mut self, event: &str) -> io::Result<()> {
        self.seq += 1;
        let record = self.list.get(self.index).cloned().unwrap_or_default();
        let v = json!({"page":self.page(),"event":event,"login":self.account["login"],"player":self.account["player"],
 "code":self.pair["code"],"active":self.active,"notice":self.notice,
 "record":record,"count":self.list.len(),"index":self.index});
        writeln!(
            io::stdout().lock(),
            "{}",
            json!({"call":"race_state","seq":self.seq,"view":v})
        )
    }
    fn command(&mut self, m: &V) -> Result<&'static str> {
        self.notice.clear();
        let op = strv(m, "op");
        match op {
            "status" => {}
            "login" if self.account.is_null() => {
                let key = hex::encode(
                    self.secret
                        .verifying_key()
                        .to_encoded_point(false)
                        .as_bytes(),
                );
                self.pair = self.post("login", json!({"key":key}))?;
                self.next = Instant::now()
                    + Duration::from_secs(self.pair["interval"].as_u64().unwrap_or(5) + 1);
                return Ok("code");
            }
            "poll" if !self.pair.is_null() => {
                if Instant::now() < self.next {
                    return Ok("waiting");
                }
                let p = self.post("poll", json!({"pair":self.pair["pair"]}))?;
                if p["pending"] == true {
                    self.next =
                        Instant::now() + Duration::from_secs(p["interval"].as_u64().unwrap_or(6));
                    return Ok("waiting");
                }
                if p["token"].is_null() {
                    return Err("登录未完成".into());
                }
                self.pair = V::Null;
                self.account = p;
                self.load();
                save(
                    &self.dir.join("session.json"),
                    &json!({"secret":hex::encode(self.secret.to_bytes()),"account":self.account}),
                )?;
                return Ok("login");
            }
            "logout" => {
                if !self.account.is_null() {
                    let _ = self.post("logout", json!({}));
                }
                self.signout()?;
                return Ok("logout");
            }
            "cancel" => {
                self.round = None;
                self.active = V::Null;
                self.pair = V::Null;
                return Ok("cancel");
            }
            _ if self.account.is_null() => return Err("请先登录 GitHub".into()),
            "arm" if self.active.is_null() => {
                if m["protocol"] == "xiaomi" && m["dir"] != 1 {
                    return Err("小米扫码只支持接收，发送请选小米 Lyra".into());
                }
                let mut round = measure::Round::new(m["dir"] == 1);
                let mut t = self.post("challenge", json!({"hash":m["hash"],"dir":m["dir"],"protocol":m["protocol"],"card":m["card"],"mode":m["mode"],"roundKey":round.public()}))?;
                if t["roundV"] != 1 {
                    return Err("竞速服务暂不支持本轮签名，请稍后重试".into());
                }
                round.arm();
                self.round = Some(round);
                t["mode"] = m["mode"].clone();
                t["dir"] = m["dir"].clone();
                t["protocol"] = m["protocol"].clone();
                t["card"] = m["card"].clone();
                t["hash"] = m["hash"].clone();
                self.active = t;
                return Ok("armed");
            }
            "finish" if !self.active.is_null() && m["run"] == self.active["run"] => {
                let t = self.active.take();
                let round = self.round.take().ok_or("缺少本轮凭证，请重新测试")?;
                if m["hash"] != t["hash"]
                    || m["dir"] != t["dir"]
                    || m["mode"] != t["mode"]
                    || m["protocol"] != t["protocol"]
                    || m["card"] != t["card"]
                    || m["bytes"] != SAMPLE_BYTES
                    || m["us"].as_u64().unwrap_or_default() < 100000
                {
                    return Err("本次传输不符合计分规则".into());
                }
                verify_trace(m)?;
                let mut proof = json!({"run":t["run"],"dir":t["dir"],"mode":t["mode"],"hash":t["hash"],"player":self.account["player"],"transfer":m["transfer"],"chain":m["chain"],"trace":m["trace"],"us":m["us"],"bytes":m["bytes"],"protocol":m["protocol"],"card":m["card"]});
                round.seal(&mut proof)?;
                // Seal the measurement immediately, not when the user later chooses to publish it.
                let signature: Signature = self.secret.sign(proof.to_string().as_bytes());
                self.list.insert(0,json!({"proof":proof,"seal":hex::encode(signature.to_bytes()),"published":false,"shared":false}));
                self.index = 0;
                self.route = "result";
                self.persist()?;
                return Ok("finish");
            }
            "older" => self.index = (self.index + 1).min(self.list.len().saturating_sub(1)),
            "newer" => self.index = self.index.saturating_sub(1),
            "submit" | "share" | "withdraw" | "remove" | "poster" => {
                let i = self.index;
                let rec = self.list.get(i).ok_or("没有成绩")?.clone();
                let mut proof = rec["proof"].clone();
                if proof["run"] != m["run"] || proof["player"] != self.account["player"] {
                    return Err("请选择本人的记录".into());
                }
                if op == "poster" {
                    poster::write(&self.dir, strv(&self.account, "login"), &rec)?;
                    return Ok("poster");
                }
                let attach = op == "share"
                    && rec["published"] == true
                    && rec["shared"] != true
                    && m["profile"].is_object();
                if rec["removed"] != true && (attach || op == "submit" && rec["published"] == false)
                {
                    use p256::ecdsa::signature::Verifier;
                    self.secret.verifying_key().verify(
                        proof.to_string().as_bytes(),
                        &Signature::from_slice(&hex::decode(strv(&rec, "seal"))?)?,
                    )?;
                    let share = !m["profile"].is_null();
                    proof["profile"] = json!(strv(&m["profile"], "sha256"));
                    let text = proof.to_string();
                    let sig: Signature = self.secret.sign(text.as_bytes());
                    let mut payload =
                        json!({"run":proof["run"],"proof":text,"sig":hex::encode(sig.to_bytes())});
                    if share {
                        payload["profile"] = m["profile"].clone()
                    }
                    self.post(op, payload)?;
                    self.list[i]["published"] = json!(true);
                    self.list[i]["shared"] = json!(share);
                    self.notice = if attach {
                        "配置已上传"
                    } else if share {
                        "成绩和配置已上传"
                    } else {
                        "成绩已上传"
                    }
                    .into();
                } else if matches!(op, "remove" | "withdraw") && rec["published"] == true {
                    self.post(op, json!({"run":proof["run"]}))?;
                    self.list[i]["shared"] = json!(false);
                    if op == "remove" {
                        self.list[i]["removed"] = json!(true);
                        self.list[i]["published"] = json!(false)
                    }
                    self.notice = "已撤回".into();
                } else {
                    return Err("该操作不适用于当前记录".into());
                }
                self.persist()?;
            }
            _ => return Err("请重新选择竞速方向".into()),
        }
        Ok("updated")
    }
}
fn main() -> Result<()> {
    let dir = std::env::args_os()
        .skip_while(|s| s != "--data")
        .nth(1)
        .ok_or("NekoDrop --data")?;
    let mut s = Session::new(dir.into())?;
    for line in io::stdin().lock().lines() {
        let m: V = serde_json::from_str(&line?)?;
        match strv(&m, "do") {
            "quit" => break,
            "config" => s.view("ready")?,
            "ui_action" if s.navigate(&m) => s.view("updated")?,
            "race" => match s.command(&m) {
                Ok("waiting") => {}
                Ok(ev) => s.view(ev)?,
                Err(e) => {
                    s.notice = e.to_string();
                    if strv(&m, "op") == "poll" {
                        s.pair = V::Null
                    }
                    s.view("error")?;
                }
            },
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qr_send_rejected_before_network_and_mode_is_sealed() -> Result<()> {
        let (_temp, mut s, mut m) = fixture()?;
        s.active["mode"] = json!("ondemand");
        m["mode"] = json!("ondemand");
        s.command(&m)?;
        assert_eq!(s.list[0]["proof"]["mode"], "ondemand");
        let err = s
            .command(&json!({"op":"arm","protocol":"xiaomi","dir":0}))
            .unwrap_err();
        assert!(err.to_string().contains("只支持接收"));
        let (_temp, mut s, mut m) = fixture()?;
        s.active["mode"] = json!("ondemand");
        m["mode"] = json!("concurrent");
        assert!(s.command(&m).is_err());
        Ok(())
    }
    fn fixture() -> Result<(tempfile::TempDir, Session, V)> {
        let dir = tempfile::tempdir()?;
        let mut s = Session::new(dir.path().to_owned())?;
        s.account = json!({"login":"tester","player":"player"});
        s.active = json!({"run":"a".repeat(64),"dir":0,"hash":"b".repeat(64),"protocol":"localsend","card":"Intel BE211"});
        s.round = Some(measure::Round::fixture());
        let mut message = s.active.clone();
        message["op"] = json!("finish");
        message["bytes"] = json!(1000000000);
        message["us"] = json!(12000000);
        message["transfer"] = json!("c".repeat(64));
        message["trace"] = json!([
            ["armed", 0, 0],
            ["bound", 0, 0],
            ["start", 0, 0],
            ["progress", 500000000, 6000000],
            ["progress", SAMPLE_BYTES, 11900000],
            ["done", SAMPLE_BYTES, 12000000]
        ]);
        seal_trace(&mut message);
        Ok((dir, s, message))
    }
    fn seal_trace(m: &mut V) {
        m["chain"] = json!(hash(
            &json!([m["run"], m["transfer"], m["trace"]]).to_string()
        ));
    }
    #[test]
    fn airdrop_file_bytes_not_archive_padding() -> Result<()> {
        let (_dir, mut s, mut msg) = fixture()?;
        s.active["protocol"] = json!("airdrop");
        msg["protocol"] = json!("airdrop");
        let active = s.active.clone();
        let mut padded = msg.clone();
        padded["trace"][4][1] = json!(SAMPLE_BYTES + 512);
        seal_trace(&mut padded);
        assert!(s.command(&padded).is_err());
        assert!(s.list.is_empty());
        s.active = active;
        s.round = Some(measure::Round::fixture());
        assert_eq!(s.command(&msg)?, "finish");
        assert_eq!(s.list.len(), 1);
        Ok(())
    }
    #[test]
    fn reject_bad_evidence_before_signing() -> Result<()> {
        for (i, bad) in [
            (0, json!(["armed", 1, 0])),
            (2, json!(["done", 0, 0])),
            (3, json!(["progress", 100000000, 0])),
            (3, json!(["progress", 99999999, 6000000])),
            (4, json!(["progress", 510000000, 6100000])),
            (4, json!(["progress", 499999999, 9000000])),
            (4, json!(["progress", 500000000, 9000000])),
            (4, json!(["progress", 700000000, 1000])),
            (5, json!(["done", SAMPLE_BYTES, 12000001])),
            (5, json!(["done", SAMPLE_BYTES - 1, 12000000])),
        ] {
            let (_tmp, mut s, mut msg) = fixture()?;
            msg["trace"][i] = bad;
            seal_trace(&mut msg);
            assert!(s.command(&msg).is_err() && s.list.is_empty());
        }
        let (_tmp, mut s, mut msg) = fixture()?;
        msg["trace"][3][1] = json!(400000000);
        assert!(s.command(&msg).is_err() && s.list.is_empty());
        Ok(())
    }
    #[test]
    fn reject_mismatch() -> Result<()> {
        for field in ["run", "dir", "hash", "protocol", "card", "bytes", "us"] {
            let (_tmp, mut s, mut msg) = fixture()?;
            msg[field] = V::Null;
            assert!(s.command(&msg).is_err());
            assert!(s.list.is_empty());
        }
        Ok(())
    }
    #[test]
    fn one_local_score_no_implicit_consent() -> Result<()> {
        let (_tmp, mut s, msg) = fixture()?;
        assert_eq!(s.command(&msg)?, "finish");
        assert!(s.command(&msg).is_err());
        s.load();
        assert_eq!(s.list.len(), 1);
        assert_eq!(s.list[0]["published"], false);
        assert_eq!(s.list[0]["shared"], false);
        let run = &msg["run"];
        s.command(&json!({"op":"poster","run":run}))?;
        assert_eq!(s.list[0]["published"], false);
        s.list[0]["proof"]["us"] = json!(100000);
        assert!(s.command(&json!({"op":"submit","run":run})).is_err());
        s.signout()?;
        assert!(s.list.is_empty());
        Ok(())
    }
}
