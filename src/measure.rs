// SPDX-License-Identifier: GPL-2.0-only
use super::*;
use std::collections::BTreeMap;

// Adjacent payload checkpoints, in decimal bytes per microsecond. A finish
// acknowledgement with no new bytes only contributes to the full-run average.
pub(super) fn peak(proof: &V) -> Option<f64> {
    let mut previous = (0u64, 0u64);
    let mut segments = 0;
    let mut best = 0f64;
    for event in proof["trace"].as_array()? {
        let e = event.as_array()?;
        let n = e.get(1)?.as_u64()?;
        let t = e.get(2)?.as_u64()?;
        let bytes = n.checked_sub(previous.0)?;
        let elapsed = t.checked_sub(previous.1)?;
        if bytes > 0 {
            if elapsed == 0 {
                return None;
            }
            best = best.max(bytes as f64 / elapsed as f64);
            segments += 1;
        }
        previous = (n, t);
    }
    (segments >= 2 && previous.0 == SAMPLE_BYTES && proof["us"] == previous.1).then_some(best)
}

type Counts = BTreeMap<u64, u64>;
#[cfg(windows)]
fn snapshot(rx: bool) -> Counts {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, MIB_IF_TABLE2,
    };
    let mut out = Counts::new();
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: Windows owns the variable-length table until FreeMibTable.
    // Only keep the local LUID and directional octets in RAM. Do not query
    // IPs, processes, packets or names. Missing sandbox access is not evidence.
    unsafe {
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return out;
        }
        let len = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table)
                .cast::<windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2>(),
            len,
        );
        for row in rows.iter().filter(|r| r.OperStatus == 1 && r.Type != 24) {
            out.insert(
                row.InterfaceLuid.Value,
                if rx { row.InOctets } else { row.OutOctets },
            );
        }
        FreeMibTable(table.cast());
    }
    out
}
#[cfg(not(windows))]
fn snapshot(_: bool) -> Counts {
    Counts::new()
}

fn coverage(before: &Counts, after: &Counts) -> &'static str {
    // The interval includes setup and verification. Other traffic or a driver
    // bypassing IP counters makes this corroboration, never transfer proof.
    if before.is_empty() || !before.keys().eq(after.keys()) {
        return "unknown";
    }
    let mut total = 0u64;
    for (id, n) in before {
        let Some(delta) = after[id].checked_sub(*n) else {
            return "unknown";
        };
        total = total.saturating_add(delta);
    }
    if total >= SAMPLE_BYTES * 9 / 10 {
        "observed"
    } else {
        "short"
    }
}

pub(super) struct Round {
    key: SigningKey,
    started: Instant,
    rx: bool,
    before: Counts,
}
impl Round {
    pub(super) fn new(rx: bool) -> Self {
        Self {
            key: SigningKey::random(&mut rand::rngs::OsRng),
            started: Instant::now(),
            rx,
            before: Counts::new(),
        }
    }
    pub(super) fn public(&self) -> String {
        hex::encode(self.key.verifying_key().to_encoded_point(false).as_bytes())
    }
    pub(super) fn arm(&mut self) {
        self.before = snapshot(self.rx);
        self.started = Instant::now();
    }
    #[cfg(test)]
    pub(super) fn fixture() -> Self {
        let mut r = Self::new(false);
        r.started -= Duration::from_secs(20);
        r
    }
    // Consume the only per-round signing key at finish. Profile sharing is a
    // separate device-authorized operation, intentionally outside this seal.
    pub(super) fn seal(self, proof: &mut V) -> Result<()> {
        let elapsed = u64::try_from(self.started.elapsed().as_micros())?;
        if proof["us"].as_u64().ok_or("计时缺失")? > elapsed {
            return Err("传输耗时超出本轮计时范围".into());
        }
        let link = coverage(&self.before, &snapshot(self.rx));
        proof["round"] = json!({"armedUs":elapsed,"link":link});
        let text = format!("nekodrop-race/round-1\n{proof}");
        let sig: Signature = self.key.sign(text.as_bytes());
        proof["round"]["sig"] = json!(hex::encode(sig.to_bytes()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interval_peak_never_falls_back_to_average() {
        let mut p = json!({"us":12500000,"trace":[["start",0,0],["progress",400000000,4000000],["progress",1000000000,12000000],["done",1000000000,12500000]]});
        assert_eq!(peak(&p), Some(100.));
        assert_eq!(1e9 / p["us"].as_f64().unwrap(), 80.);
        p["trace"][1][2] = json!(0);
        assert_eq!(peak(&p), None);
        p["trace"] = json!([["done", 1000000000, 12500000]]);
        assert_eq!(peak(&p), None);
    }
    #[test]
    fn missing_interface_and_reset_are_not_short() {
        let a = Counts::from([(1, 200)]);
        assert_eq!(coverage(&a, &Counts::new()), "unknown");
        assert_eq!(coverage(&a, &Counts::from([(1, 10)])), "unknown");
        assert_eq!(coverage(&a, &Counts::from([(1, 8000000)])), "short");
        assert_eq!(coverage(&a, &Counts::from([(1, SAMPLE_BYTES)])), "observed");
    }
    #[test]
    fn independent_clock_and_one_use_signature() -> Result<()> {
        use p256::ecdsa::{VerifyingKey, signature::Verifier};
        let mut p =
            json!({"us":12_000_000,"run":"a".repeat(64),"mode":null,"trace":[["start",0,0]]});
        assert!(Round::new(false).seal(&mut p).is_err());
        let r = Round::fixture();
        let key = r.public();
        r.seal(&mut p)?;
        if let Ok(path) = std::env::var("RACE_ROUND_FIXTURE") {
            fs::write(path, json!({"public":key,"proof":p}).to_string())?;
        }
        let vk = VerifyingKey::from_sec1_bytes(&hex::decode(key)?)?;
        let sig = Signature::from_slice(&hex::decode(
            p["round"]
                .as_object_mut()
                .unwrap()
                .remove("sig")
                .unwrap()
                .as_str()
                .unwrap(),
        )?)?;
        vk.verify(format!("nekodrop-race/round-1\n{p}").as_bytes(), &sig)?;
        p["us"] = json!(8_000_000);
        assert!(
            vk.verify(format!("nekodrop-race/round-1\n{p}").as_bytes(), &sig)
                .is_err()
        );
        Ok(())
    }
}
