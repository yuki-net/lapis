use super::super::*;
struct DocumentFixture;
impl Render for DocumentFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn committed_drop_focuses_the_panel_that_contains_the_tab(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        for (position, edge) in [
            (ZonePosition::Main, None),
            (ZonePosition::Left, Some(PanelEdge::Right)),
            (ZonePosition::Right, Some(PanelEdge::Left)),
            (ZonePosition::Bottom, Some(PanelEdge::Top)),
        ] {
            let document = cx.new(|_| DocumentFixture);
            let shell = cx.new(|cx| {
                Shell::new(
                    document.into(),
                    HashMap::new(),
                    crate::test_support::registry(),
                    cx,
                )
            });
            shell.update(cx, |shell, cx| {
                let source = shell
                    .shell
                    .layout
                    .open_tab(ZonePosition::Main, PanelTab::tool("source"))
                    .unwrap();
                let target = shell
                    .shell
                    .layout
                    .open_tab(position, PanelTab::tool("target"))
                    .unwrap();
                let tab = PanelTab::tool("source");
                shell.zone_bounds.borrow_mut().insert(
                    position,
                    gpui::Bounds::new(point(px(0.0), px(0.0)), gpui::size(px(900.0), px(600.0))),
                );
                let drop = edge.map_or_else(
                    || PanelDrop::Into(target.clone()),
                    |edge| PanelDrop::Edge {
                        panel: target.clone(),
                        edge,
                    },
                );
                shell.drop_panel_tab(source, tab.clone(), drop, cx);
                let actual = shell.shell.layout.panel_for_tab(&tab).unwrap();
                assert_eq!(shell.shell.focused_panel, Some(actual.clone()));
                if edge.is_some() {
                    assert_ne!(actual, target);
                }
                assert_eq!(
                    shell
                        .shell
                        .layout
                        .placements()
                        .iter()
                        .filter(|(placed, _)| placed == &tab)
                        .count(),
                    1
                );
                assert!(shell.shell.layout.valid());
            });
        }
    });
}
