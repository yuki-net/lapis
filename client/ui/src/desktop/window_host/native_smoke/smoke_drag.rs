// この module の中身は Win32 のメッセージ送信だけで、他の OS では何も持たない。
#[cfg(target_os = "windows")]
use super::*;

#[cfg(target_os = "windows")]
pub(super) async fn simulate_tab_drag(
    root: &WeakEntity<DesktopRoot>,
    shell: &Entity<Shell>,
    handle: gpui::AnyWindowHandle,
    cancel: bool,
    destination: Option<(gpui::AnyWindowHandle, &Entity<Shell>)>,
    cx: &mut gpui::AsyncApp,
) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Graphics::Gdi::ScreenToClient,
        UI::WindowsAndMessaging::{
            PostMessageW, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
        },
    };
    let original_window_count = cx.update(|cx| cx.windows().len()).unwrap();
    let (hwnd, start, mut end) = handle
        .update(cx, |_, window, cx| {
            window.draw(cx).clear();
            let bounds = shell.read(cx).zone_panel_bounds.borrow()[&ZonePosition::Main];
            if shell.read(cx).detached {
                assert!(
                    bounds.size.height > window.viewport_size().height - gpui::px(100.),
                    "Detached panel must fill its Window"
                );
            }
            let scale = window.scale_factor();
            let start = bounds.origin + gpui::point(gpui::px(50.), gpui::px(17.));
            let pack = |x: f32, y: f32| {
                LPARAM(
                    (((y * scale).round() as i16 as u16 as u32) << 16
                        | (x * scale).round() as i16 as u16 as u32) as isize,
                )
            };
            let raw = HasWindowHandle::window_handle(window).unwrap().as_raw();
            let RawWindowHandle::Win32(raw) = raw else {
                panic!("Windows handle required");
            };
            (
                raw.hwnd.get(),
                pack(f32::from(start.x), f32::from(start.y)),
                pack(f32::from(window.viewport_size().width) + 60., 80.),
            )
        })
        .unwrap();
    let hwnd = HWND(hwnd as *mut _);
    // smoke モードの自プロセス Window のみにイベントを送る。
    unsafe { PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), start) }.unwrap();
    let moved = LPARAM(start.0 + 20);
    unsafe { PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(1), moved) }.unwrap();
    wait_for_drag_state(cx, true, original_window_count + 1).await;
    // MouseDownによる文書選択のworker応答を待つ。未完了操作中は製品側が移動を拒否する。
    wait_for(root, cx, None).await;
    if cancel {
        unsafe { PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(0x1b), LPARAM(1)) }.unwrap();
        unsafe {
            PostMessageW(
                Some(hwnd),
                WM_KEYUP,
                WPARAM(0x1b),
                LPARAM(0xc0000001_u32 as isize),
            )
        }
        .unwrap();
        wait_for_drag_state(cx, false, original_window_count).await;
    }
    // sourceの選択によるactivateが終わった後でdrop先を最前面にする。
    // 先に上げるとRootのactivateが覆い、別Windowへのdropを検証できない。
    if let Some((target, shell)) = destination {
        let destination = show_drop_target(target, shell, cx);
        let mut point = windows::Win32::Foundation::POINT {
            x: destination.x,
            y: destination.y,
        };
        assert!(unsafe { ScreenToClient(hwnd, &mut point) }.as_bool());
        end =
            LPARAM(((point.y as i16 as u16 as u32) << 16 | point.x as i16 as u16 as u32) as isize);
    }
    unsafe { PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), end) }.unwrap();
    wait_for_drag_state(
        cx,
        false,
        original_window_count + usize::from(!cancel && destination.is_none()),
    )
    .await;
}

#[cfg(target_os = "windows")]
pub(super) async fn verify_panel_drag_resize(
    root: &WeakEntity<DesktopRoot>,
    handle: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE},
    };
    let shell = root.update(cx, |root, _| root.shell.clone()).unwrap();
    let original = shell
        .read_with(cx, |shell, _| shell.shell.layout.clone())
        .unwrap();
    shell
        .update(cx, |shell, cx| {
            shell
                .shell
                .layout
                .open_tab(
                    ZonePosition::Left,
                    PanelTab::tool(crate::features::id::VIEW_PREVIEW),
                )
                .unwrap();
            cx.notify();
        })
        .unwrap();
    let _ = show_drop_target(handle, &shell, cx);
    let count = cx.update(|cx| cx.windows().len()).unwrap();
    let (hwnd, start, moved, end) = handle
        .update(cx, |_, window, cx| {
            window.draw(cx).clear();
            let shell = shell.read(cx);
            let source = shell.zone_panel_bounds.borrow()[&ZonePosition::Left];
            let target = shell.zone_panel_bounds.borrow()[&ZonePosition::Left];
            let scale = window.scale_factor();
            let pack = |x: f32, y: f32| {
                LPARAM(
                    (((y * scale).round() as i16 as u16 as u32) << 16
                        | (x * scale).round() as i16 as u16 as u32) as isize,
                )
            };
            let x = f32::from(source.origin.x) + 50.0;
            let y = f32::from(source.origin.y) + 17.0;
            let end_x = f32::from(target.origin.x + target.size.width) - 2.0;
            let end_y = f32::from(target.origin.y + target.size.height / 2.0);
            let RawWindowHandle::Win32(raw) =
                HasWindowHandle::window_handle(window).unwrap().as_raw()
            else {
                panic!("Windows handle required")
            };
            (
                raw.hwnd.get(),
                pack(x, y),
                pack(x + 20.0, y),
                pack(end_x, end_y),
            )
        })
        .unwrap();
    let hwnd = HWND(hwnd as *mut _);
    unsafe { PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), start) }.unwrap();
    unsafe { PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(1), moved) }.unwrap();
    wait_for_drag_state(cx, true, count + 1).await;
    unsafe { PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(1), end) }.unwrap();
    crate::timer::Timer::after(std::time::Duration::from_millis(80)).await;
    unsafe { PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), end) }.unwrap();
    wait_for_drag_state(cx, false, count).await;
    crate::timer::Timer::after(std::time::Duration::from_millis(160)).await;
    let (before, down, shifted) = handle
        .update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear();
            let shell = shell.read(cx);
            let files = PanelTab::tool(crate::features::id::VIEW_FILES);
            let added = shell
                .shell
                .layout
                .panel_for_tab(&files)
                .expect("moved file tab");
            assert_eq!(
                shell.shell.layout.zone_for_panel(&added).unwrap(),
                ZonePosition::Left
            );
            let ids = shell
                .shell
                .layout
                .panel_ids()
                .into_iter()
                .filter(|id| {
                    shell
                        .shell
                        .layout
                        .zone_for_panel(id)
                        .is_some_and(|zone| zone == ZonePosition::Left)
                })
                .collect::<Vec<_>>();
            assert_eq!(ids.len(), 2);
            let first = shell.panel_bounds.borrow()[&ids[0]];
            let scale = window.scale_factor();
            let x = f32::from(first.origin.x + first.size.width) + 4.0;
            let y = f32::from(first.origin.y + first.size.height / 2.0);
            let pack = |x: f32, y: f32| {
                LPARAM(
                    (((y * scale).round() as i16 as u16 as u32) << 16
                        | (x * scale).round() as i16 as u16 as u32) as isize,
                )
            };
            (shell.shell.layout.capture(), pack(x, y), pack(x - 40.0, y))
        })
        .unwrap();
    unsafe { PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), down) }.unwrap();
    unsafe { PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(1), shifted) }.unwrap();
    unsafe { PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), shifted) }.unwrap();
    crate::timer::Timer::after(std::time::Duration::from_millis(100)).await;
    shell
        .update(cx, |shell, cx| {
            assert_ne!(
                shell.shell.layout.capture(),
                before,
                "Panel boundary resize must change layout"
            );
            shell.shell.layout = original;
            cx.notify();
        })
        .unwrap();
    eprintln!("SMOKE Panel edge drop and boundary resize OK");
}

#[cfg(target_os = "windows")]
pub(super) async fn wait_for_drag_state(
    cx: &mut gpui::AsyncApp,
    dragging: bool,
    window_count: usize,
) {
    for _ in 0..125 {
        if cx
            .update(|cx| cx.has_active_drag() == dragging && cx.windows().len() == window_count)
            .unwrap()
        {
            return;
        }
        crate::timer::Timer::after(std::time::Duration::from_millis(16)).await;
    }
    panic!("Native drag state did not settle (dragging={dragging}, windows={window_count})");
}

#[cfg(target_os = "windows")]
pub(super) fn show_drop_target(
    handle: gpui::AnyWindowHandle,
    shell: &Entity<Shell>,
    cx: &mut gpui::AsyncApp,
) -> drag::ScreenPoint {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::{HWND, POINT},
        UI::WindowsAndMessaging::{
            GetClassNameW, HWND_TOP, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SetWindowPos, ShowWindow, WindowFromPoint,
        },
    };
    handle
        .update(cx, |_, window, cx| {
            window.draw(cx).clear();
            let shell = shell.read(cx);
            let position = shell
                .zone_panel_bounds
                .borrow()
                .get(&ZonePosition::Main)
                .copied()
                .or_else(|| shell.zone_bounds.borrow().get(&ZonePosition::Main).copied())
                .expect("Main Zone bounds")
                .center();
            let RawWindowHandle::Win32(raw) =
                HasWindowHandle::window_handle(window).unwrap().as_raw()
            else {
                panic!("Windows handle required")
            };
            let hwnd = HWND(raw.hwnd.get() as *mut _);
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
            unsafe {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            }
            .unwrap();
            let point = drag::screen_position(position, window).unwrap();
            let hit = unsafe {
                WindowFromPoint(POINT {
                    x: point.x,
                    y: point.y,
                })
            };
            let mut class = [0u16; 256];
            let length = unsafe { GetClassNameW(hit, &mut class) } as usize;
            assert!(
                drag::is_source_window(window, point),
                "Native hit test did not select the fixture window: hit class={}",
                String::from_utf16_lossy(&class[..length]),
            );
            point
        })
        .unwrap()
}

#[cfg(target_os = "windows")]
pub(super) async fn verify_drag_routes(
    root: &WeakEntity<DesktopRoot>,
    handle: gpui::AnyWindowHandle,
    id: &DocumentId,
    cx: &mut gpui::AsyncApp,
) {
    let (first, second, first_handle, first_shell, second_handle, second_shell, root_shell) = root
        .update(cx, |root, cx| {
            let first = root.group.read(cx).layout.tabs[&PanelTab::Document(id.clone())].0;
            let second = root.group.update(cx, |group, _| group.layout.add_window());
            let group = root.group.clone();
            let weak_root = cx.entity().downgrade();
            let worker = root.worker.clone();
            let options = crate::desktop::window_options(cx);
            cx.open_window(options, move |window, cx| {
                cx.new(|cx| WindowHost::new(group, second, weak_root, worker, window, cx))
            })
            .unwrap();
            let members = &root.group.read(cx).members;
            (
                first,
                second,
                members[&first].handle,
                members[&first].shell.clone(),
                members[&second].handle,
                members[&second].shell.clone(),
                root.shell.clone(),
            )
        })
        .unwrap();
    // 新しいNative Windowの生成・初回描画を待つ。
    wait_for(root, cx, Some(3)).await;
    simulate_tab_drag(
        root,
        &first_shell,
        first_handle,
        false,
        Some((second_handle, &second_shell)),
        cx,
    )
    .await;
    wait_for(root, cx, None).await;
    root.update(cx, |root, cx| {
        assert_eq!(root.group.read(cx).documents(second), vec![id.clone()]);
        assert!(root.group.read(cx).documents(first).is_empty());
    })
    .unwrap();
    simulate_tab_drag(
        root,
        &second_shell,
        second_handle,
        false,
        Some((handle, &root_shell)),
        cx,
    )
    .await;
    wait_for(root, cx, None).await;
    root.update(cx, |root, cx| {
        assert!(root.group.read(cx).documents(ROOT_HOST).contains(id));
        assert_eq!(root.editor.read(cx).document_id().as_ref(), Some(id));
    })
    .unwrap();
    simulate_tab_drag(
        root,
        &root_shell,
        handle,
        false,
        Some((second_handle, &second_shell)),
        cx,
    )
    .await;
    wait_for(root, cx, None).await;
    root.update(cx, |root, cx| {
        assert_eq!(root.group.read(cx).documents(second), vec![id.clone()]);
        eprintln!("SMOKE sibling and overlapping Root/child drag redock OK");
    })
    .unwrap();
    first_handle
        .update(cx, |_, window, cx| {
            root.update(cx, |root, cx| root.close_hosts(first, None, window, cx))
                .unwrap();
        })
        .unwrap();
    wait_for(root, cx, Some(2)).await;
}
