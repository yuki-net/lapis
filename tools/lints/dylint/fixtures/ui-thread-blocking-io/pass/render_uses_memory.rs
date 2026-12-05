// 描画中はメモリ上の値だけを触り、I/O は描画の外で行う。
use std::fs;

trait Render {
    fn render(&mut self);
}

struct Preview {
    icon: Vec<u8>,
}

impl Render for Preview {
    fn render(&mut self) {
        let _ = self.icon.len();
    }
}

fn load_icon(path: &str) -> Vec<u8> {
    fs::read(path).unwrap_or_default()
}

fn main() {
    let _ = load_icon("assets/icon.png");
}
