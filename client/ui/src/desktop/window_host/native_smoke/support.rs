use super::*;

pub(super) async fn wait_for(
    root: &WeakEntity<DesktopRoot>,
    cx: &mut gpui::AsyncApp,
    windows: Option<usize>,
) {
    for _ in 0..625 {
        crate::timer::Timer::after(std::time::Duration::from_millis(16)).await;
        if root
            .update(cx, |root, cx| {
                let group = root.group.read(cx);
                windows.is_none_or(|expected| cx.windows().len() == expected)
                    && !group.closing
                    && group
                        .members
                        .values()
                        .all(|member| !member.editor.read(cx).has_in_flight())
            })
            .unwrap()
        {
            return;
        }
    }
    panic!("Native Window smoke did not settle");
}
