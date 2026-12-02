use super::*;

struct Empty;
impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// 個体を作る機能の最小実装。Resource の反映と終了を記録する。
#[derive(Default)]
struct RecordingLifecycle {
    created: Vec<ViewInstanceId>,
    bound: Vec<(ViewInstanceId, Option<String>, bool)>,
    released: Vec<ViewInstanceId>,
    closed: Vec<ViewInstanceId>,
    requires_confirmation: bool,
}

impl ViewLifecycle for RecordingLifecycle {
    fn create(&mut self, instance: &ViewInstanceId, cx: &mut App) -> Option<AnyView> {
        use gpui::AppContext;
        self.created.push(instance.clone());
        Some(cx.new(|_| Empty).into())
    }

    fn activate(
        &mut self,
        instance: &ViewInstanceId,
        resource: Option<&str>,
        visible: bool,
        _: &mut App,
    ) {
        self.bound
            .push((instance.clone(), resource.map(ToOwned::to_owned), visible));
    }

    fn deactivate(&mut self, instance: &ViewInstanceId, _: &mut App) {
        self.closed.push(instance.clone());
    }

    fn release(&mut self, instance: &ViewInstanceId) {
        self.released.push(instance.clone());
    }

    fn requires_close_confirmation(&self, _: &ViewInstanceId, _: &App) -> bool {
        self.requires_confirmation
    }
}

mod tests_a;
mod tests_b;
