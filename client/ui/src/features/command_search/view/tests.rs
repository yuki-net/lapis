use super::*;

fn search_item(command: &str) -> SearchItem {
    SearchItem {
        command: CommandId::new(command),
        title: command.to_owned(),
        shortcut: String::new(),
    }
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

#[test]
fn double_shift_triggers_once_within_interval() {
    let start = Instant::now();
    let mut detector = DoubleShiftDetector::default();
    assert!(!detector.modifiers_changed(shift(), start));
    assert!(!detector.modifiers_changed(Modifiers::default(), start));
    assert!(detector.modifiers_changed(shift(), start + Duration::from_millis(499)));
    assert!(!detector.modifiers_changed(shift(), start + Duration::from_millis(500)));
}

#[test]
fn double_shift_ignores_hold_and_intervening_key() {
    let start = Instant::now();
    let mut detector = DoubleShiftDetector::default();
    assert!(!detector.modifiers_changed(shift(), start));
    assert!(!detector.modifiers_changed(shift(), start + Duration::from_millis(50)));
    detector.normal_key_pressed();
    assert!(!detector.modifiers_changed(Modifiers::default(), start));
    assert!(!detector.modifiers_changed(shift(), start + Duration::from_millis(100)));
}

#[test]
fn double_shift_restarts_after_timeout_and_rejects_modifier_chords() {
    let start = Instant::now();
    let mut detector = DoubleShiftDetector::default();
    assert!(!detector.modifiers_changed(shift(), start));
    assert!(!detector.modifiers_changed(Modifiers::default(), start));
    assert!(!detector.modifiers_changed(shift(), start + Duration::from_millis(501)));
    assert!(!detector.modifiers_changed(Modifiers::default(), start));
    assert!(!detector.modifiers_changed(
        Modifiers {
            shift: true,
            control: true,
            ..Modifiers::default()
        },
        start + Duration::from_millis(600),
    ));
}

#[test]
fn result_selection_wraps_with_up_and_down() {
    assert_eq!(previous_selection(0, 3), Some(2));
    assert_eq!(previous_selection(2, 3), Some(1));
    assert_eq!(next_selection(2, 3), Some(0));
    assert_eq!(next_selection(0, 3), Some(1));
    assert_eq!(previous_selection(0, 0), None);
    assert_eq!(next_selection(0, 0), None);
}

#[test]
fn clamp_range_handles_out_of_bounds_and_empty_query() {
    assert_eq!(clamp_query_range("", 0..18), 0..0);
    assert_eq!(clamp_query_range("", 10..20), 0..0);
    assert_eq!(clamp_query_range("hello", 0..10), 0..5);
    assert_eq!(clamp_query_range("hello", 2..4), 2..4);
}

#[test]
fn enter_executes_the_currently_selected_command() {
    let matches = vec![search_item("command.first"), search_item("command.second")];
    assert_eq!(
        selected_command(&matches, 1).unwrap().as_str(),
        "command.second"
    );
    assert!(selected_command(&matches, 2).is_none());
}
#[gpui::test]
fn categories_only_run_available_providers_and_reset_on_reopen(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let search = cx.update(|cx| cx.new(|cx| QuickSearch::new(cx, |_, _, _| {})));
    cx.update(|cx| {
        search.update(cx, |search, cx| {
            let provider = CommandSearchProvider::new(vec![search_item("command.first")]);
            search.open_universal(
                provider.clone(),
                &protocol_types::localization::LocaleId::new("en-US"),
                cx,
            );
            assert_eq!(search.matches.len(), 1);
            search.select_category(SearchCategory::Files, cx);
            assert!(search.matches.is_empty());
            search.select_category(SearchCategory::Actions, cx);
            assert_eq!(search.matches.len(), 1);
            search.select_category(SearchCategory::Text, cx);
            search.open_universal(
                provider,
                &protocol_types::localization::LocaleId::new("en-US"),
                cx,
            );
            assert_eq!(search.category, SearchCategory::All);
            assert_eq!(search.matches.len(), 1);
        });
    });
}
