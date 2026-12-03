//! OS Window と Feature の所有を分離する。Detached は既存 worker を共有する。
use std::collections::HashMap;

pub(crate) use client_shell::chrome;
mod close;
mod desktop_root;
pub(crate) mod drag;
mod group;
mod host;
#[cfg(not(target_family = "wasm"))]
mod native_smoke;

#[cfg(not(target_family = "wasm"))]
pub(crate) use native_smoke::run_native_smoke;

pub(crate) use desktop_root::wait_client;
pub(crate) use group::{HostMember, WindowGroup};
use host::WindowHost;

use gpui::{
    AppContext, Context, Entity, Focusable, Render, Subscription, WeakEntity, Window, prelude::*,
};
use protocol_types::editor_core::DocumentId;

use crate::{
    client_adapter::ClientSnapshot,
    commands::UiCommand,
    features::editor::{Editor, EditorEvent},
    root::DesktopRoot,
    shell::{
        PanelTab,
        main::{Shell, ShellPresentation},
        window_group::{GroupLayout, HostId, ROOT_HOST, TabDestination},
    },
};
use protocol_types::extension_ui::ZonePosition;

/// Moves tabs already present in the shell to their recorded panels for this host.
fn apply_panel_layout(
    group: &Entity<WindowGroup>,
    host: HostId,
    shell: &Entity<Shell>,
    cx: &mut gpui::App,
) {
    let placements = group
        .read(cx)
        .layout
        .tabs
        .iter()
        .filter(|(_, (owner, _))| *owner == host)
        .map(|(tab, (_, target_panel))| (tab.clone(), target_panel.clone()))
        .collect::<Vec<_>>();
    let pending_pins = group.read(cx).layout.pending_pins.clone();
    let mut applied_pins = Vec::new();
    shell.update(cx, |shell, cx| {
        let mut changed = false;
        for (tab, target) in placements {
            if pending_pins.get(&tab) == Some(&host)
                && shell.shell.layout.set_tab_pinned(&tab, true)
            {
                applied_pins.push(tab.clone());
                changed = true;
            }
            let source = shell.shell.layout.panel_for_tab(&tab);
            if source.as_ref().is_some_and(|source| match &target {
                TabDestination::Panel(target) => source == target,
                TabDestination::Zone(position) => shell
                    .shell
                    .layout
                    .zone_for_panel(source)
                    .is_some_and(|zone| zone == *position),
            }) {
                continue;
            }
            let success = match target {
                TabDestination::Panel(target) if shell.shell.layout.panel(&target).is_some() => {
                    shell.shell.open_panel_tab(&target, tab.clone())
                }
                TabDestination::Zone(position) => shell
                    .shell
                    .layout
                    .move_tab_to_zone(position, tab.clone(), crate::time::Instant::now())
                    .is_ok(),
                TabDestination::Panel(_) => shell
                    .shell
                    .layout
                    .move_tab_to_zone(ZonePosition::Main, tab.clone(), crate::time::Instant::now())
                    .is_ok(),
            };
            if success {
                if pending_pins.get(&tab) == Some(&host)
                    && shell.shell.layout.set_tab_pinned(&tab, true)
                {
                    applied_pins.push(tab.clone());
                }
                if let Some(source) = source
                    && shell
                        .shell
                        .layout
                        .panel(&source)
                        .is_some_and(|panel| panel.tabs.is_empty())
                {
                    shell.schedule_empty_close(source, cx);
                }
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    });
    if !applied_pins.is_empty() {
        group.update(cx, |group, _| {
            for tab in applied_pins {
                group.layout.pending_pins.remove(&tab);
            }
        });
    }
}

#[cfg(test)]
mod close_tests;
