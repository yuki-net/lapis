use client_shell::extension_ui::FeatureRegistry;
use protocol_types::extension_ui::FeatureDescriptor;

pub(crate) mod command_search;
pub(crate) mod conversation;
pub(crate) mod editor;
pub(crate) mod files;
pub(crate) mod preview;
pub(crate) mod resource_manager;
pub(crate) mod search;
pub(crate) mod settings;
pub(crate) use client_runtime::{settings_coordinator, settings_sources};
pub(crate) use client_terminal_ui as terminal;
pub(crate) mod update;

pub mod id {
    pub use client_shell::ids::*;
}

/// 本体の組み込み宣言だけを登録した目録。
pub fn bundled_registry() -> FeatureRegistry {
    registry([])
}

/// 組み込み宣言と、Composition Root が組み立てた拡張の宣言を登録する。
pub fn registry(extensions: impl IntoIterator<Item = FeatureDescriptor>) -> FeatureRegistry {
    let mut registry = FeatureRegistry::default();
    let shell = FeatureDescriptor::core(id::FEATURE_SHELL)
        .contributes(
            protocol_types::extension_ui::UiContribution::panel_view(
                id::VIEW_NOTIFICATIONS,
                protocol_types::extension_ui::ZonePosition::Right,
                [protocol_types::extension_ui::ZonePosition::Right],
                "view.notifications",
                "problems",
                0,
            )
            .hidden_in_picker(),
        )
        .contributes(
            protocol_types::extension_ui::UiContribution::settings_view(
                id::VIEW_SETTINGS,
                "view.settings",
                "settings",
            )
            .feature_owned_scroll(),
        );
    let builtin = client_shell::chrome::declaration::builtin_chrome();
    let shell = builtin
        .commands
        .iter()
        .filter(|command| command.palette)
        .fold(shell, |descriptor, command| {
            let mut contribution = protocol_types::extension_ui::UiContribution::command(
                command.id.as_str(),
                command.label.as_str(),
                command.icon.as_str(),
                command.order,
            );
            if let Some(category) = &command.category {
                contribution = contribution.category(category.as_str());
            }
            descriptor.contributes(contribution)
        });
    let descriptors = vec![
        shell,
        FeatureDescriptor::core(id::FEATURE_COMMAND_SEARCH).contributes(
            protocol_types::extension_ui::UiContribution::view(
                id::VIEW_COMMAND_SEARCH,
                protocol_types::extension_ui::UiSlot::SideDock,
                "view.command-search",
                "search",
                5,
            )
            .feature_owned_scroll(),
        ),
        editor::descriptor(),
        conversation::descriptor(),
        files::descriptor(),
        search::descriptor(),
        preview::descriptor(),
        terminal::descriptor(),
        resource_manager::descriptor(),
        editor::rust_descriptor(),
        preview::markdown_descriptor(),
    ];
    #[cfg(debug_assertions)]
    let descriptors = {
        let mut descriptors = descriptors;
        // コマンド宣言はコアの宣言表が持つ。ここでは有効化条件だけを足す。
        descriptors.push(FeatureDescriptor::bundled(
            id::FEATURE_DEVTOOLS,
            [
                protocol_types::extension_ui::ActivationCondition::OnCommand(
                    id::COMMAND_TOGGLE_DEVTOOL.into(),
                ),
            ],
        ));
        descriptors
    };
    for descriptor in descriptors.into_iter().chain(extensions) {
        registry
            .register(descriptor)
            .expect("built-in feature IDs are unique");
    }
    registry
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_shell::extension_ui::ActivationEvent;
    use protocol_types::extension_ui::{
        CommandId, PanelScrollPolicy, ScrollAxis, UiSlot, ViewId, ZonePosition,
    };

    #[test]
    fn built_in_features_follow_documented_activation_boundaries() {
        let mut registry = bundled_registry();
        assert!(registry.state(id::FEATURE_EDITOR).running);
        assert!(!registry.state(id::FEATURE_FILES).loaded);
        assert!(!registry.state(id::FEATURE_RESOURCES).running);

        registry.activate(ActivationEvent::WorkspaceOpened);
        assert!(registry.state(id::FEATURE_FILES).running);
        assert!(!registry.state(id::FEATURE_RESOURCES).running);

        registry.set_active_view(UiSlot::BottomDock, Some(ViewId::new(id::VIEW_RESOURCES)));
        assert!(registry.state(id::FEATURE_RESOURCES).running);
        registry.set_active_view(UiSlot::BottomDock, Some(ViewId::new(id::VIEW_TERMINAL)));
        assert!(!registry.state(id::FEATURE_RESOURCES).running);

        registry.activate(ActivationEvent::CommandInvoked(CommandId::new(
            id::COMMAND_FIND_WORKSPACE,
        )));
        assert!(registry.state(id::FEATURE_SEARCH).running);
    }

    #[test]
    fn terminal_is_the_only_multiple_instance_built_in_view() {
        let registry = bundled_registry();
        let policy = |view_id: &str| {
            [
                ZonePosition::Main,
                ZonePosition::Left,
                ZonePosition::Bottom,
                ZonePosition::Right,
            ]
            .into_iter()
            .flat_map(|position| registry.zone_contributions(position))
            .find(|contribution| {
                contribution
                    .view
                    .as_ref()
                    .is_some_and(|view| view.as_str() == view_id)
            })
            .map(|contribution| contribution.instance_policy)
            .expect("built-in view is registered")
        };
        // Terminal だけをタブ単位の個体にする。他の Tool は単一実体を共有する。
        assert_eq!(
            policy(id::VIEW_TERMINAL),
            protocol_types::extension_ui::ToolInstancePolicy::Multiple
        );
        for view in [
            id::VIEW_FILES,
            id::VIEW_RESOURCES,
            id::VIEW_SEARCH,
            id::VIEW_PROJECT_TASKS,
            id::VIEW_PREVIEW,
            id::VIEW_SETTINGS,
        ] {
            assert_eq!(
                policy(view),
                protocol_types::extension_ui::ToolInstancePolicy::Shared,
                "{view}"
            );
        }
    }

    #[test]
    fn process_features_declare_workspace_process_capability() {
        for feature in [id::FEATURE_TERMINAL, id::FEATURE_RUST] {
            let descriptor = bundled_registry()
                .descriptor(feature)
                .expect("built-in descriptor exists")
                .clone();
            assert!(
                descriptor
                    .required_capabilities
                    .iter()
                    .any(|capability| capability.as_str() == "workspace.process")
            );
        }
    }

    #[test]
    fn built_in_views_declare_scroll_ownership() {
        let registry = bundled_registry();
        let policy = |view_id: &str| {
            [
                ZonePosition::Main,
                ZonePosition::Left,
                ZonePosition::Bottom,
                ZonePosition::Right,
            ]
            .into_iter()
            .flat_map(|position| registry.zone_contributions(position))
            .find(|contribution| {
                contribution
                    .view
                    .as_ref()
                    .is_some_and(|view| view.as_str() == view_id)
            })
            .map(|contribution| contribution.scroll_policy)
            .expect("built-in view is registered")
        };

        for view in [
            id::VIEW_COMMAND_SEARCH,
            id::VIEW_TERMINAL,
            id::VIEW_SETTINGS,
        ] {
            assert_eq!(policy(view), PanelScrollPolicy::FeatureOwned);
        }

        for view in [
            id::VIEW_FILES,
            id::VIEW_SEARCH,
            id::VIEW_PROJECT_TASKS,
            id::VIEW_PREVIEW,
            id::VIEW_RESOURCES,
        ] {
            assert_eq!(
                policy(view),
                PanelScrollPolicy::Panel(ScrollAxis::Both),
                "{view}"
            );
        }
    }
    /// Git のような外部拡張の宣言は本体の目録に含めず、Composition Root が渡す。
    #[test]
    fn extension_descriptors_join_the_registry_without_being_built_in() {
        let view = ViewId::new("ext.example.view");
        let mut registry = registry([FeatureDescriptor::bundled(
            "ext.example",
            [protocol_types::extension_ui::ActivationCondition::OnView(
                view.clone(),
            )],
        )
        .contributes(protocol_types::extension_ui::UiContribution::view(
            view.as_str(),
            UiSlot::ToolDock,
            "view.git",
            "git",
            10,
        ))]);
        assert!(registry.descriptor("ext.example").is_some());
        assert!(!registry.state("ext.example").running);

        registry.set_active_view(UiSlot::ToolDock, Some(view));
        assert!(registry.state("ext.example").running);
    }

    #[test]
    fn settings_view_is_available_only_in_main_panel() {
        let registry = bundled_registry();
        let contribution = registry
            .zone_contributions(protocol_types::extension_ui::ZonePosition::Main)
            .into_iter()
            .find(|contribution| {
                contribution
                    .view
                    .as_ref()
                    .is_some_and(|view| view.as_str() == id::VIEW_SETTINGS)
            })
            .expect("settings view is registered");

        assert_eq!(
            contribution.allowed_zones,
            [protocol_types::extension_ui::ZonePosition::Main]
        );
        assert!(
            registry
                .zone_contributions(protocol_types::extension_ui::ZonePosition::Left)
                .into_iter()
                .all(|candidate| candidate
                    .view
                    .as_ref()
                    .is_none_or(|view| view.as_str() != id::VIEW_SETTINGS))
        );
    }

    #[test]
    fn workbench_commands_are_registered_through_the_core_registry() {
        let registry = bundled_registry();
        let commands = registry
            .contributions(UiSlot::CommandPalette)
            .into_iter()
            .filter_map(|contribution| contribution.command.as_ref())
            .map(|command| command.as_str().to_owned())
            .collect::<Vec<_>>();

        for command in [
            id::COMMAND_BIND_VIEW_SHARED,
            id::COMMAND_ACCEPT_REMOTE_WORKBENCH,
            id::COMMAND_RETRY_LOCAL_WORKBENCH,
        ] {
            assert!(commands.iter().any(|registered| registered == command));
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn debug_build_registers_inspector_command() {
        let registry = bundled_registry();
        assert!(
            registry
                .contributions(UiSlot::CommandPalette)
                .iter()
                .any(|contribution| contribution
                    .command
                    .as_ref()
                    .is_some_and(|command| { command.as_str() == id::COMMAND_TOGGLE_DEVTOOL }))
        );
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn release_build_does_not_register_inspector_command() {
        assert!(
            bundled_registry()
                .contributions(UiSlot::CommandPalette)
                .iter()
                .all(|contribution| {
                    contribution.command.as_ref().is_none_or(|command| {
                        command.as_str() != "snowfairy.command.dev.toggle-devtool"
                    })
                })
        );
    }
}
