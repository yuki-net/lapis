// await の後に世代を確認せず状態を書いている。
struct Panel {
    value: u32,
    request: u32,
}

impl Panel {
    async fn fetch(request: u32) -> u32 {
        request
    }

    async fn refresh(&mut self) {
        let reply = Self::fetch(self.request).await;
        self.value = reply;
    }
}

fn main() {}
