// SPDX-License-Identifier: GPL-2.0-only
//! A small offline pixel typeface keeps the card identical across Windows locales.
use super::*;
const PAPER: [u8; 3] = [251, 248, 238];
const INK: [u8; 3] = [32, 32, 29];
const RED: [u8; 3] = [241, 79, 35];
const GLYPHS: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ./-_@+()";
const ROWS: [[u8; 7]; 44] = [
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [30, 1, 1, 14, 1, 1, 30],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 16, 30, 1, 1, 30],
    [14, 16, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 1, 14],
    [14, 17, 17, 31, 17, 17, 17],
    [30, 17, 17, 30, 17, 17, 30],
    [15, 16, 16, 16, 16, 16, 15],
    [30, 17, 17, 17, 17, 17, 30],
    [31, 16, 16, 30, 16, 16, 31],
    [31, 16, 16, 30, 16, 16, 16],
    [15, 16, 16, 23, 17, 17, 15],
    [17, 17, 17, 31, 17, 17, 17],
    [14, 4, 4, 4, 4, 4, 14],
    [7, 2, 2, 2, 2, 18, 12],
    [17, 18, 20, 24, 20, 18, 17],
    [16, 16, 16, 16, 16, 16, 31],
    [17, 27, 21, 21, 17, 17, 17],
    [17, 25, 25, 21, 19, 19, 17],
    [14, 17, 17, 17, 17, 17, 14],
    [30, 17, 17, 30, 16, 16, 16],
    [14, 17, 17, 17, 21, 18, 13],
    [30, 17, 17, 30, 20, 18, 17],
    [15, 16, 16, 14, 1, 1, 30],
    [31, 4, 4, 4, 4, 4, 4],
    [17, 17, 17, 17, 17, 17, 14],
    [17, 17, 17, 17, 17, 10, 4],
    [17, 17, 17, 21, 21, 21, 10],
    [17, 17, 10, 4, 10, 17, 17],
    [17, 17, 10, 4, 4, 4, 4],
    [31, 1, 2, 4, 8, 16, 31],
    [0, 0, 0, 0, 0, 6, 6],
    [1, 1, 2, 4, 8, 16, 16],
    [0, 0, 0, 31, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 31],
    [14, 17, 23, 21, 23, 16, 15],
    [0, 4, 4, 31, 4, 4, 0],
    [2, 4, 8, 8, 8, 4, 2],
    [8, 4, 2, 2, 2, 4, 8],
];
struct Canvas(Vec<u8>);
impl Canvas {
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: [u8; 3]) {
        for row in y..(y + h).min(675) {
            for col in x..(x + w).min(1200) {
                let i = (row * 1200 + col) * 3;
                self.0[i..i + 3].copy_from_slice(&color)
            }
        }
    }
    fn text(&mut self, x: usize, y: usize, n: usize, color: [u8; 3], msg: &str) {
        for (i, c) in msg.to_ascii_uppercase().chars().enumerate() {
            let Some(index) = GLYPHS.find(c) else {
                continue;
            };
            for (j, bits) in ROWS[index].iter().enumerate() {
                for k in 0..5 {
                    if bits & (16 >> k) != 0 {
                        self.rect(x + (i * 6 + k) * n, y + j * n, n, n, color)
                    }
                }
            }
        }
    }
}
pub fn write(dir: &Path, login: &str, rec: &V) -> Result<()> {
    let proof = &rec["proof"];
    let published = rec["published"] == true;
    let mut c = Canvas(PAPER.repeat(1200 * 675));
    c.rect(0, 0, 1200, 15, RED);
    c.text(58, 63, 6, INK, "NEKODROP");
    c.text(390, 63, 6, RED, "RACE");
    for y in 0..4 {
        for x in 0..14 {
            if (x + y) % 2 == 0 {
                c.rect(946 + x * 14, 53 + y * 14, 14, 14, INK)
            }
        }
    }
    c.rect(58, 148, 1084, 3, INK);
    c.text(
        58,
        191,
        5,
        INK,
        if proof["dir"] == 0 {
            "SEND    /    1 GB"
        } else {
            "RECEIVE    /    1 GB"
        },
    );
    let peak = measure::peak(proof)
        .map(|v| format!("{v:.2}"))
        .unwrap_or_else(|| "--".to_owned());
    let peak_label = format!("PEAK  {peak} MB/S");
    let peak_size = (452 / (6 * peak_label.len())).clamp(2, 4);
    c.text(
        1142 - 6 * peak_size * peak_label.len(),
        191,
        peak_size,
        INK,
        &peak_label,
    );
    c.text(940, 305, 5, INK, "AVG");
    let rate = format!("{:.2}", 1e9 / proof["us"].as_f64().ok_or("未计时")?);
    let size = (848 / (6 * rate.len())).min(22);
    c.text(58, 418 - 7 * size, size, RED, &rate);
    c.text(940, 362, 8, INK, "MB/S");
    c.text(
        58,
        471,
        4,
        INK,
        &format!("@{}", login.chars().take(41).collect::<String>()),
    );
    let link = format!("{}   /   {}", strv(proof, "protocol"), strv(proof, "card"));
    c.text(58, 529, (1060 / (link.len() * 6)).clamp(2, 4), INK, &link);
    c.rect(0, 594, 1200, 81, INK);
    c.text(
        58,
        625,
        3,
        PAPER,
        if published {
            "SUBMITTED / SINGLE"
        } else {
            "LOCAL ONLY"
        },
    );
    c.text(
        716,
        625,
        3,
        PAPER,
        &format!("RUN / {}", strv(proof, "run").get(..16).unwrap_or("")),
    );
    let mut out = tempfile::NamedTempFile::new_in(dir)?;
    let mut png = png::Encoder::new(&mut out, 1200, 675);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    {
        let mut w = png.write_header()?;
        w.write_image_data(&c.0)?;
        w.finish()?;
    }
    out.persist(dir.join("card.png"))?;
    Ok(())
}
#[cfg(test)]
#[test]
fn local_card() -> Result<()> {
    let dir = tempfile::tempdir()?;
    write(
        dir.path(),
        "test-runner",
        &json!({"proof":{"us":12500000,"dir":1,"protocol":"airdrop","card":"Intel BE211","run":"0000000000000000"}}),
    )?;
    let file = dir.path().join("card.png");
    assert!(file.metadata()?.len() < 2000000);
    if let Ok(out) = std::env::var("RACE_POSTER_TEST") {
        fs::copy(file, out)?;
    }
    Ok(())
}
