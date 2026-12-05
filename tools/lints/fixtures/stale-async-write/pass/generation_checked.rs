// 世代が変わっていたら結果を捨てる。
struct Gate {
    generation: u32,
}

struct Panel {
    value: u32,
    request: u32,
    gate: Gate,
}

impl Panel {
    async fn fetch(request: u32) -> u32 {
        request
    }

    async fn refresh(&mut self) {
        let generation = self.gate.generation;
        let reply = Self::fetch(self.request).await;
        if self.gate.generation != generation {
            return;
        }
        self.value = reply;
    }
}

fn main() {}
