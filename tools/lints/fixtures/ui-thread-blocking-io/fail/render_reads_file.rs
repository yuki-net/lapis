// 描画中にファイルを読んでいる（UI thread が止まる）。
use std::fs;

trait Render {
    fn render(&mut self);
}

struct Preview;

impl Render for Preview {
    fn render(&mut self) {
        let icon = fs::read("assets/icon.png").unwrap_or_default();
        let _ = icon.len();
    }
}

fn main() {}
