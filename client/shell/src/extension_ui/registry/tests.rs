use super::*;

#[test]
fn hidden_contributions_remain_available_for_layout() {
    let mut registry = FeatureRegistry::default();
    registry
        .register(
            FeatureDescriptor::core("core.test").contributes(
                UiContribution::view("view.hidden", UiSlot::SideDock, "title", "icon", 0)
                    .hidden_in_picker(),
            ),
        )
        .unwrap();
    assert_eq!(registry.zone_contributions(ZonePosition::Right).len(), 1);
    assert!(registry.tool_contributions(ZonePosition::Right).is_empty());
}

#[test]
fn registration_rejects_contributions_without_an_icon() {
    let mut registry = FeatureRegistry::default();
    assert!(
        registry
            .register(
                FeatureDescriptor::core("core.no-icon").contributes(UiContribution::view(
                    "view.no-icon",
                    UiSlot::ToolDock,
                    "title",
                    "",
                    0,
                )),
            )
            .is_err()
    );
    assert!(registry.declaration(&ViewId::new("view.no-icon")).is_none());
}

use types::extension_ui::{IconId, MessageId};

struct InstanceCounter(usize);

#[test]
fn rekey_preserves_aliases_and_prevents_reusing_another_views_old_id() {
    let mut registry = FeatureRegistry::default();
    for (feature, view) in [("one", "example.one"), ("two", "example.two")] {
        registry
            .register(
                FeatureDescriptor::core(feature).contributes(UiContribution::view(
                    view,
                    UiSlot::BottomDock,
                    "title",
                    "icon",
                    0,
                )),
            )
            .unwrap();
    }
    let one = ViewId::new("example.one");
    let renamed = ViewId::new("example.renamed");
    let two = ViewId::new("example.two");
    assert!(registry.rekey_view(&one, &renamed));
    assert!(!registry.rekey_view(&two, &one));
    assert_eq!(registry.resolve_view(&one), renamed);
    assert!(registry.rekey_view(&renamed, &one));
    assert_eq!(registry.resolve_view(&renamed), one);
}
impl gpui::Render for InstanceCounter {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div()
    }
}

/// 個体を作る機能の最小実装。作った Entity を記録する。
#[derive(Default)]
struct CounterLifecycle {
    created: Vec<gpui::Entity<InstanceCounter>>,
}

impl ViewLifecycle for CounterLifecycle {
    fn create(&mut self, _: &ViewInstanceId, cx: &mut App) -> Option<AnyView> {
        use gpui::AppContext;
        let entity = cx.new(|_| InstanceCounter(0));
        self.created.push(entity.clone());
        Some(entity.into())
    }
}

#[test]
fn declared_open_command_tracks_availability_and_rejects_collisions() {
    let mut registry = FeatureRegistry::default();
    let view = ViewId::new("example.view");
    registry
        .register(
            FeatureDescriptor::core("example").contributes(
                UiContribution::view(view.clone(), UiSlot::BottomDock, "title", "icon", 0)
                    .multiple_instances(),
            ),
        )
        .unwrap();
    registry.register_view_lifecycle(
        view.clone(),
        Rc::new(RefCell::new(CounterLifecycle::default())),
    );
    let command = CommandId::new("example.open");
    assert!(registry.set_view_open_command(view.clone(), Some(command.clone())));
    assert_eq!(registry.view_for_open_command(&command), Some(view.clone()));
    registry.set_view_available(view.clone(), false);
    assert_eq!(registry.view_for_open_command(&command), None);
    registry.set_view_available(view.clone(), true);
    assert_eq!(registry.view_for_open_command(&command), Some(view.clone()));
    let other = ViewId::new("other.view");
    assert!(!registry.set_view_open_command(other, Some(command.clone())));
    assert_eq!(registry.view_for_open_command(&command), Some(view.clone()));
    assert!(registry.set_view_open_command(view, None));
    assert_eq!(registry.view_for_open_command(&command), None);
}

#[gpui::test]
fn unavailable_view_keeps_existing_instances_and_blocks_new_ones(cx: &mut gpui::TestAppContext) {
    let mut registry = FeatureRegistry::default();
    let view = ViewId::new("example.view");
    registry
        .register(
            FeatureDescriptor::core("example").contributes(
                UiContribution::view(view.clone(), UiSlot::BottomDock, "title", "icon", 0)
                    .multiple_instances(),
            ),
        )
        .unwrap();
    registry.register_view_lifecycle(
        view.clone(),
        Rc::new(RefCell::new(CounterLifecycle::default())),
    );
    let first = ViewInstanceId::new("one");
    let second = ViewInstanceId::new("two");
    cx.update(|cx| {
        assert!(registry.ensure_view_instance(&view, &first, cx));
        registry.set_view_available(view.clone(), false);
        assert!(!registry.can_create_view(&view, ToolInstancePolicy::Multiple));
        assert!(registry.ensure_view_instance(&view, &first, cx));
        assert!(!registry.ensure_view_instance(&view, &second, cx));
        assert!(registry.instance_view(&first).is_some());
        registry.set_view_available(view.clone(), true);
        assert!(registry.ensure_view_instance(&view, &second, cx));
    });
}

#[gpui::test]
fn multiple_views_own_independent_entities_and_reuse_the_same_instance(
    cx: &mut gpui::TestAppContext,
) {
    let mut registry = FeatureRegistry::default();
    let view = ViewId::new("counter");
    registry
        .register(
            FeatureDescriptor::core("counter").contributes(
                UiContribution::view(view.clone(), UiSlot::ToolDock, "counter", "counter", 0)
                    .multiple_instances(),
            ),
        )
        .unwrap();
    // 宣言だけではMultipleを有効化しない。個体を所有する機能の登録が要る。
    assert!(!registry.can_create_view(&view, ToolInstancePolicy::Multiple));
    let lifecycle = Rc::new(RefCell::new(CounterLifecycle::default()));
    registry.register_view_lifecycle(view.clone(), lifecycle.clone());
    assert!(registry.can_create_view(&view, ToolInstancePolicy::Multiple));
    let first = ViewInstanceId::new("one");
    let second = ViewInstanceId::new("two");
    cx.update(|cx| {
        assert!(registry.ensure_view_instance(&view, &first, cx));
        assert!(registry.ensure_view_instance(&view, &second, cx));
        assert!(registry.ensure_view_instance(&view, &first, cx));
        let created = &lifecycle.borrow().created;
        assert_eq!(created.len(), 2);
        let first_entity = created[0].clone();
        let second_entity = created[1].clone();
        first_entity.update(cx, |counter, _| counter.0 = 7);
        assert_eq!(first_entity.read(cx).0, 7);
        assert_eq!(second_entity.read(cx).0, 0);
        assert_ne!(
            registry.instance_view(&first).unwrap().entity_id(),
            registry.instance_view(&second).unwrap().entity_id()
        );
    });
}

#[gpui::test]
fn shared_views_reuse_registered_entity(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    cx.update(|cx| {
        let mut registry = FeatureRegistry::default();
        let view = ViewId::new("shared");
        registry
            .register(
                FeatureDescriptor::core("shared").contributes(UiContribution::view(
                    view.clone(),
                    UiSlot::ToolDock,
                    "shared",
                    "shared",
                    0,
                )),
            )
            .unwrap();
        let entity = cx.new(|_| InstanceCounter(0));
        registry.register_shared_view(view.clone(), entity.clone().into());
        let instance = shared_tool_instance(&view);
        assert!(registry.ensure_view_instance(&view, &instance, cx));
        assert!(registry.ensure_view_instance(&view, &instance, cx));
        assert_eq!(
            registry.instance_view(&instance).unwrap().entity_id(),
            entity.entity_id()
        );
    });
}

#[test]
fn bundled_feature_loads_only_when_its_view_is_active() {
    let mut registry = FeatureRegistry::default();
    registry
        .register(
            FeatureDescriptor::bundled(
                "feature.git",
                [ActivationCondition::OnView(ViewId::new("view.git"))],
            )
            .contributes(UiContribution::view(
                "view.git",
                UiSlot::ToolDock,
                MessageId::new("view.git.title"),
                IconId::new("git-branch"),
                20,
            )),
        )
        .unwrap();

    assert_eq!(
        registry.state("feature.git"),
        FeatureState {
            installed: true,
            loaded: false,
            running: false,
        }
    );
    registry.set_active_view(UiSlot::ToolDock, Some(ViewId::new("view.git")));
    assert!(registry.state("feature.git").running);
    registry.set_active_view(UiSlot::ToolDock, Some(ViewId::new("view.files")));
    assert!(registry.state("feature.git").loaded);
    assert!(!registry.state("feature.git").running);
}

#[test]
fn contributions_are_ordered_independently_from_registration() {
    let mut registry = FeatureRegistry::default();
    for (id, order) in [("view.second", 20), ("view.first", 10)] {
        registry
            .register(
                FeatureDescriptor::bundled(
                    format!("feature.{id}"),
                    [ActivationCondition::OnView(ViewId::new(id))],
                )
                .contributes(UiContribution::view(
                    id,
                    UiSlot::ToolDock,
                    format!("{id}.title"),
                    "view",
                    order,
                )),
            )
            .unwrap();
    }
    let views = registry
        .contributions(UiSlot::ToolDock)
        .into_iter()
        .filter_map(|item| item.view.as_ref().map(ViewId::as_str))
        .collect::<Vec<_>>();
    assert_eq!(views, ["view.first", "view.second"]);
}

#[test]
fn command_activation_runs_until_the_command_finishes() {
    let mut registry = FeatureRegistry::default();
    let command = CommandId::new("command.search");
    registry
        .register(FeatureDescriptor::bundled(
            "feature.search",
            [ActivationCondition::OnCommand(command.clone())],
        ))
        .unwrap();

    registry.activate(ActivationEvent::CommandInvoked(command.clone()));
    registry.set_active_view(UiSlot::ToolDock, Some(ViewId::new("view.search")));
    assert!(registry.state("feature.search").running);

    registry.deactivate_command(&command);
    assert!(registry.state("feature.search").loaded);
    assert!(!registry.state("feature.search").running);
}

#[test]
fn picker_contributions_respect_visibility_conditions() {
    let view = ViewId::new("view.workspace-only");
    let mut registry = FeatureRegistry::default();
    registry
        .register(
            FeatureDescriptor::bundled(
                "feature.workspace-only",
                [ActivationCondition::OnWorkspaceOpen],
            )
            .contributes(
                UiContribution::view(
                    view.clone(),
                    UiSlot::ToolDock,
                    "view.workspace-only.title",
                    "workspace",
                    1,
                )
                .visible_when_workspace_open(),
            ),
        )
        .unwrap();

    assert!(registry.zone_contributions(ZonePosition::Left).is_empty());
    registry.activate(ActivationEvent::WorkspaceOpened);
    assert_eq!(
        registry
            .zone_contributions(ZonePosition::Left)
            .first()
            .and_then(|contribution| contribution.view.as_ref()),
        Some(&view)
    );
}

#[test]
fn providers_share_a_renderer_by_content_type_and_off_removes_public_views() {
    let content_type = "example.grid.v1";
    let renderer = Rc::new(RefCell::new(CounterLifecycle::default()));
    let mut registry = FeatureRegistry::default();
    registry.register_content_renderer(content_type, renderer.clone());
    let declaration = |owner: &str, id: &str| {
        let view = ContributedView {
            id: id.into(),
            content_type: content_type.into(),
            title: "title".into(),
            default_zone: types::extension_ui::ContributedZone::Bottom,
            multiple_instances: true,
            open_command: Some(format!("{owner}.open")),
        };
        (
            view.clone(),
            UiContribution::view(view.id, UiSlot::BottomDock, view.title, "terminal", 10)
                .multiple_instances()
                .references_external_resource(),
        )
    };
    registry
        .sync_providers(vec![
            (
                "example.one".into(),
                vec![declaration("example.one", "example.one.view")],
            ),
            (
                "example.two".into(),
                vec![declaration("example.two", "example.two.view")],
            ),
        ])
        .unwrap();
    let first = ViewId::new("example.one.view");
    let second = ViewId::new("example.two.view");
    assert_eq!(registry.content_type(&first), Some(content_type));
    assert_eq!(registry.content_type(&second), Some(content_type));
    assert!(registry.lifecycle(&first).is_some());
    assert!(registry.lifecycle(&second).is_some());
    assert_eq!(registry.provider_view_ids().count(), 2);

    registry
        .sync_providers(vec![(
            "example.two".into(),
            vec![declaration("example.two", "example.two.view")],
        )])
        .unwrap();
    assert!(registry.declaration(&first).is_none());
    assert!(registry.declaration(&second).is_some());
    assert!(registry.content_type(&first).is_none());
    assert!(registry.content_type(&second).is_some());
}
