use super::{
    elements::inspection::Inspection, inspector_controller::InspectorController, tool::DevToolTab,
};
use gpui::{
    Context, DivInspectorState, Entity, Inspector, IntoElement, Modifiers, Pixels, Render,
    ScrollDelta, ScrollWheelEvent, TestAppContext, TouchPhase, VisualTestContext, Window,
    WindowHandle, div, point, prelude::*, px, rgb,
};

struct Target {
    width: Pixels,
    child: bool,
}
impl Render for Target {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id("fixture-root").size_full().child(
            div()
                .id("fixture-parent")
                .w(self.width)
                .h(px(150.))
                .p_4()
                .border_2()
                .when(self.child, |el| {
                    el.child(
                        div()
                            .id("fixture-child")
                            .w(px(60.))
                            .h(px(40.))
                            .bg(rgb(0xff0000)),
                    )
                }),
        )
    }
}

fn setup(cx: &mut TestAppContext) -> WindowHandle<Target> {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    cx.update(super::init);
    cx.add_window(|_, _| Target {
        width: px(200.),
        child: true,
    })
}

fn draw<V: 'static>(target: WindowHandle<V>, cx: &mut TestAppContext) {
    cx.update_window(target.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear();
    })
    .unwrap();
    cx.run_until_parked();
}

#[derive(Clone)]
struct DragToken;
struct DragGhost;
impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(0.))
    }
}
struct DropFixture(std::rc::Rc<std::cell::Cell<usize>>);
impl Render for DropFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let drops = self.0.clone();
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .id("drag-source")
                    .size(px(100.))
                    .on_drag(DragToken, |_, _, _, cx| cx.new(|_| DragGhost)),
            )
            .child(
                div()
                    .id("drop-target")
                    .size(px(100.))
                    .on_drop(move |_: &DragToken, _, _| drops.set(drops.get() + 1)),
            )
    }
}

fn inspector(target: WindowHandle<Target>, cx: &mut TestAppContext) -> Entity<Inspector> {
    let viewer = cx.read(|cx| {
        cx.global::<InspectorController>()
            .inspector_handle(target.window_id())
    });
    viewer
        .unwrap()
        .downcast::<Inspector>()
        .unwrap()
        .root(cx)
        .unwrap()
}

struct CachedTarget(Entity<Target>);
impl Render for CachedTarget {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            gpui::AnyView::from(self.0.clone()).cached(gpui::StyleRefinement {
                size: gpui::SizeRefinement {
                    width: Some(px(200.).into()),
                    height: Some(px(150.).into()),
                },
                ..Default::default()
            }),
        )
    }
}

struct SourceProbe {
    div: gpui::Div,
    calls: std::rc::Rc<std::cell::Cell<usize>>,
}

struct LargeTarget;

impl Render for LargeTarget {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().children(
            (0..3000usize).map(|index| div().id(("large-child", index)).w_full().h(px(1.))),
        )
    }
}

impl gpui::Element for SourceProbe {
    type RequestLayoutState = <gpui::Div as gpui::Element>::RequestLayoutState;
    type PrepaintState = <gpui::Div as gpui::Element>::PrepaintState;
    fn id(&self) -> Option<gpui::ElementId> {
        gpui::Element::id(&self.div)
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.calls.set(self.calls.get() + 1);
        Some(std::panic::Location::caller())
    }
    fn request_layout(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        self.div.request_layout(id, inspector, window, cx)
    }
    fn prepaint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Self::PrepaintState {
        self.div.prepaint(id, inspector, bounds, state, window, cx)
    }
    fn paint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.div
            .paint(id, inspector, bounds, state, prepaint, window, cx);
    }
}
impl IntoElement for SourceProbe {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
struct ProbeTarget(std::rc::Rc<std::cell::Cell<usize>>);
impl Render for ProbeTarget {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        SourceProbe {
            div: div().size_full(),
            calls: self.0.clone(),
        }
    }
}

mod drag;
mod render;
mod sessions;
