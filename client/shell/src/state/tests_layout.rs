use crate::ids as id;
use client_ui_kit::time::Instant;
use std::time::Duration;

use super::*;

#[test]
fn editing_picker_query_resets_keyboard_selection() {
    let mut shell = ShellState {
        tool_picker_selected: 10,
        ..Default::default()
    };
    shell.set_tool_picker_query("terminal");
    assert_eq!(shell.tool_picker_selected, 0);
    shell.tool_picker_selected = 4;
    shell.set_tool_picker_query("termina");
    assert_eq!(shell.tool_picker_selected, 0);
}

#[test]
fn left_and_right_span_transitions_are_independent() {
    let start = Instant::now();
    let left_state = ShellState {
        bottom_span_left_transition: Some(PanelSpanTransition::from_visual(0.0, 0.0, true, start)),
        ..ShellState::default()
    };

    assert!(left_state.left_side_shortening(start + Duration::from_millis(45)) > 0.0);
    assert_eq!(left_state.right_side_shortening(start), 0.0);

    let both_state = ShellState {
        bottom_span_left_transition: Some(PanelSpanTransition::from_visual(0.0, 0.0, true, start)),
        bottom_span_right_transition: Some(PanelSpanTransition::from_visual(0.0, 0.0, true, start)),
        ..ShellState::default()
    };

    assert!(both_state.right_side_shortening(start + Duration::from_millis(45)) > 0.0);
    assert!(both_state.bottom_span_is_animating(start));
}
#[test]
fn span_transition_runs_side_and_bottom_in_sequence() {
    let start = Instant::now();
    let opening = PanelSpanTransition::from_visual(0.0, 0.0, true, start);

    let opening_side_phase = start + Duration::from_millis(40);
    assert!(!opening.spans_layout(opening_side_phase));
    assert!(opening.side_shortening(opening_side_phase) > 0.0);
    assert_eq!(opening.bottom_extent(opening_side_phase), 0.0);

    let opening_bottom_phase = start + Duration::from_millis(120);
    assert!(opening.spans_layout(opening_bottom_phase));
    assert_eq!(opening.side_shortening(opening_bottom_phase), 1.0);
    assert!(opening.bottom_extent(opening_bottom_phase) > 0.0);

    let closing = PanelSpanTransition::from_visual(1.0, 1.0, false, start);
    let closing_bottom_phase = start + Duration::from_millis(40);
    assert!(closing.spans_layout(closing_bottom_phase));
    assert_eq!(closing.side_shortening(closing_bottom_phase), 1.0);
    assert!(closing.bottom_extent(closing_bottom_phase) < 1.0);

    let closing_side_phase = start + Duration::from_millis(120);
    assert!(!closing.spans_layout(closing_side_phase));
    assert_eq!(closing.bottom_extent(closing_side_phase), 0.0);
    assert!(closing.side_shortening(closing_side_phase) < 1.0);
}

#[test]
fn span_transition_reverses_from_the_current_visual_state() {
    let start = Instant::now();
    let opening = PanelSpanTransition::from_visual(0.0, 0.0, true, start);
    let reverse_at = start + Duration::from_millis(120);
    let side_at_reverse = opening.side_shortening(reverse_at);
    let bottom_at_reverse = opening.bottom_extent(reverse_at);
    let closing =
        PanelSpanTransition::from_visual(side_at_reverse, bottom_at_reverse, false, reverse_at);

    let after_reverse = reverse_at + Duration::from_millis(40);
    assert_eq!(closing.side_shortening(after_reverse), side_at_reverse);
    assert!(closing.bottom_extent(after_reverse) < bottom_at_reverse);

    let reopen_at = after_reverse;
    let reopening = PanelSpanTransition::from_visual(
        closing.side_shortening(reopen_at),
        closing.bottom_extent(reopen_at),
        true,
        reopen_at,
    );
    assert!(
        reopening.bottom_extent(reopen_at + Duration::from_millis(40))
            > closing.bottom_extent(reopen_at)
    );
}

#[test]
fn moving_a_tab_removes_it_from_source_and_activates_target() {
    let mut state = ShellState::default();
    let tab = PanelTab::tool(id::VIEW_FILES);
    let source = state.layout.find_tab(&tab).unwrap();
    let target = state
        .layout
        .move_tab_to_zone(ZonePosition::Main, tab.clone(), Instant::now())
        .unwrap();
    assert_ne!(source, target);
    assert_eq!(state.layout.panel(&target).unwrap().active, Some(tab));
    assert!(state.layout.panel(&source).unwrap().tabs.is_empty());
}

#[test]
fn moving_a_tab_to_closed_panel_does_not_change_state_at_action_boundary() {
    let mut state = ShellState::default();
    let tab = PanelTab::tool(id::VIEW_FILES);
    let source = state.layout.find_tab(&tab).unwrap();
    let target = state
        .layout
        .open_tab(ZonePosition::Right, PanelTab::tool("other"))
        .unwrap();
    state.layout.set_panel_open(&target, false);
    let before = state.layout.capture();
    assert!(
        state
            .layout
            .drop_tab(
                &source,
                &tab,
                &crate::PanelDrop::Into(target),
                (400.0, 400.0),
                Instant::now()
            )
            .is_err()
    );
    assert_eq!(state.layout.capture(), before);
}

#[test]
fn removing_last_tab_closes_panel_after_transition() {
    let mut state = ShellState::default();
    let files = PanelTab::tool(id::VIEW_FILES);
    let panel_id = state.layout.find_tab(&files).unwrap();
    let terminal = PanelTab::tool(id::VIEW_TERMINAL);
    state
        .layout
        .open_tab(ZonePosition::Left, terminal.clone())
        .unwrap();
    assert!(state.layout.remove_tab(&panel_id, &files, Instant::now()));
    assert_eq!(
        state.layout.panel(&panel_id).unwrap().active,
        Some(terminal.clone())
    );
    let now = Instant::now();
    assert!(state.layout.remove_tab(&panel_id, &terminal, now));
    assert!(state.layout.panel(&panel_id).is_some());
    state
        .layout
        .finish_due_closes(now + crate::panel_transition::PANEL_ANIMATION_DURATION);
    assert!(state.layout.panel(&panel_id).is_none());
    assert!(!state.layout.zone_open(ZonePosition::Left));
}

#[test]
fn closing_panel_remains_until_its_transition_completes() {
    let mut state = ShellState::default();
    let tab = PanelTab::tool(id::VIEW_FILES);
    let panel_id = state.layout.find_tab(&tab).unwrap();
    let now = Instant::now();
    assert!(state.layout.remove_tab(&panel_id, &tab, now));
    assert!(!state.layout.finish_due_closes(now));
    assert!(state.layout.panel(&panel_id).is_some());
    assert!(
        state
            .layout
            .finish_due_closes(now + crate::panel_transition::PANEL_ANIMATION_DURATION)
    );
    assert!(state.layout.panel(&panel_id).is_none());
}

#[test]
fn reopening_a_panel_cancels_its_pending_empty_close() {
    let mut state = ShellState::default();
    let tab = PanelTab::tool(id::VIEW_FILES);
    let panel_id = state.layout.find_tab(&tab).unwrap();
    let now = Instant::now();
    state.layout.remove_tab(&panel_id, &tab, now);
    assert!(state.open_panel_tab(&panel_id, tab.clone()));
    state
        .layout
        .finish_due_closes(now + crate::panel_transition::PANEL_ANIMATION_DURATION);
    assert!(state.layout.panel(&panel_id).unwrap().contains(&tab));
}

#[test]
fn restored_layout_excludes_empty_closing_panels() {
    let mut state = ShellState::default();
    let tab = PanelTab::tool(id::VIEW_FILES);
    let panel_id = state.layout.find_tab(&tab).unwrap();
    state.layout.remove_tab(&panel_id, &tab, Instant::now());
    let saved = state.layout.capture();
    let restored = DockLayout::restore(&saved, |_| None).unwrap();
    assert!(restored.panel(&panel_id).is_none());
    assert!(!restored.has_closing_panels());
}
