//! GPUI の描画フェーズでブロッキング I/O を呼んでいる箇所を検出する。

use rustc_errors::DiagDecorator;
use rustc_hir::def::{DefKind, Res};
use rustc_hir::intravisit::{self, FnKind, Visitor};
use rustc_hir::{Body, Expr, ExprKind, FnDecl, Item, ItemKind};
use rustc_lint::{LateContext, LateLintPass, LintContext};
use rustc_span::Span;
use rustc_span::def_id::LocalDefId;

dylint_linting::declare_lint! {
    /// 描画中にブロッキング I/O を呼ぶと、ウィンドウ全体が止まる。
    pub UI_THREAD_BLOCKING_IO,
    Warn,
    "GPUI の描画中にブロッキング I/O を呼んでいる"
}

/// 描画フェーズとみなす trait。GPUI はこれらを UI thread で呼ぶ。
const RENDER_TRAITS: [&str; 3] = ["Render", "RenderOnce", "Element"];

#[derive(Default)]
pub struct UiThreadBlockingIo {
    render_items: Vec<LocalDefId>,
}

dylint_linting::impl_lint_pass!(UiThreadBlockingIo => [UI_THREAD_BLOCKING_IO]);

impl<'tcx> LateLintPass<'tcx> for UiThreadBlockingIo {
    fn check_item(&mut self, cx: &LateContext<'tcx>, item: &'tcx Item<'tcx>) {
        let ItemKind::Impl(impl_) = item.kind else {
            return;
        };
        let Some(header) = impl_.of_trait else {
            return;
        };
        let Res::Def(DefKind::Trait, trait_def_id) = header.trait_ref.path.res else {
            return;
        };
        let name = cx.tcx.item_name(trait_def_id);
        if !RENDER_TRAITS.iter().any(|render| *render == name.as_str()) {
            return;
        }
        self.render_items
            .extend(impl_.items.iter().map(|item| item.owner_id.def_id));
    }

    fn check_fn(
        &mut self,
        cx: &LateContext<'tcx>,
        _: FnKind<'tcx>,
        _: &'tcx FnDecl<'tcx>,
        body: &'tcx Body<'tcx>,
        _: Span,
        def_id: LocalDefId,
    ) {
        if !self.render_items.contains(&def_id) {
            return;
        }
        let mut visitor = BlockingCalls {
            cx,
            hits: Vec::new(),
        };
        visitor.visit_expr(body.value);
        for (span, path) in visitor.hits {
            cx.emit_span_lint(
                UI_THREAD_BLOCKING_IO,
                span,
                DiagDecorator(move |diag| {
                    diag.primary_message(format!("描画中にブロッキング I/O {path} を呼んでいる"));
                }),
            );
        }
    }
}

/// 描画中に呼ぶと UI thread を止める API。解決済みの path で判定し、同名の別関数を拾わない。
fn is_blocking(path: &str) -> bool {
    path.starts_with("std::fs::")
        || path.starts_with("std::process::Command::")
        || path.starts_with("std::io::stdio")
        || path == "std::thread::sleep"
        || path == "std::net::TcpStream::connect"
        || path.ends_with("::block_on")
}

struct BlockingCalls<'a, 'tcx> {
    cx: &'a LateContext<'tcx>,
    hits: Vec<(Span, String)>,
}

impl<'tcx> Visitor<'tcx> for BlockingCalls<'_, 'tcx> {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        if let Some(path) = callee_path(self.cx, expr)
            && is_blocking(&path)
        {
            self.hits.push((expr.span, path));
        }
        intravisit::walk_expr(self, expr);
    }
}

/// 呼び出し式の解決済み path を返す。
fn callee_path(cx: &LateContext<'_>, expr: &Expr<'_>) -> Option<String> {
    let def_id = match expr.kind {
        ExprKind::Call(callee, _) => match callee.kind {
            ExprKind::Path(ref qpath) => match cx.qpath_res(qpath, callee.hir_id) {
                Res::Def(_, def_id) => def_id,
                _ => return None,
            },
            _ => return None,
        },
        ExprKind::MethodCall(..) => cx.typeck_results().type_dependent_def_id(expr.hir_id)?,
        _ => return None,
    };
    Some(cx.tcx.def_path_str(def_id))
}
