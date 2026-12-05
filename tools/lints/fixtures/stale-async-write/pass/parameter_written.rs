// await の結果ではなく引数を書いている。古い結果ではない。
struct Sync {
    workspace: u32,
    connection: u32,
}

impl Sync {
    async fn fetch(request: u32) -> u32 {
        request
    }

    async fn open(&mut self, workspace: u32) {
        let snapshot = Self::fetch(self.connection).await;
        self.workspace = workspace;
        let _ = snapshot;
    }
}

fn main() {}
