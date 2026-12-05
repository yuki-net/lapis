//! 古い非同期結果で状態を上書きする箇所を検出する。

use rustc_errors::DiagDecorator;
use rustc_hir::def::Res;
use rustc_hir::intravisit::{self, Visitor};
use rustc_hir::{
    self as hir, Body, ClosureKind, CoroutineDesugaring, CoroutineKind, Expr, ExprKind, HirId,
    IsAsync, LetStmt, MatchSource, Node, Pat, PatKind, QPath,
};
use rustc_lint::{LateContext, LateLintPass, LintContext};
use rustc_span::Span;

dylint_linting::declare_lint! {
    /// await の後に世代を確認せず状態を書くと、古い結果が新しい状態を上書きする。
    pub STALE_ASYNC_WRITE,
    Warn,
    "古い非同期結果で状態を上書きしている"
}

/// ガードとみなす識別子。世代・通し番号を表す名前だけを対象にする。
const GUARD_NAMES: [&str; 5] = ["token", "generation", "epoch", "sequence", "applies"];

#[derive(Default)]
pub struct StaleAsyncWrite;

dylint_linting::impl_lint_pass!(StaleAsyncWrite => [STALE_ASYNC_WRITE]);

impl<'tcx> LateLintPass<'tcx> for StaleAsyncWrite {
    fn check_body(&mut self, cx: &LateContext<'tcx>, body: &Body<'tcx>) {
        if !is_async_body(cx, body) {
            return;
        }
        let mut visitor = AwaitedWrites::default();
        visitor.visit_expr(body.value);
        for span in visitor.hits {
            cx.emit_span_lint(
                STALE_ASYNC_WRITE,
                span,
                DiagDecorator(|diag| {
                    diag.primary_message("await の後に世代を確認せず状態を上書きしている");
                }),
            );
        }
    }
}

/// async fn と async ブロック・async closure の body を対象にする。
fn is_async_body(cx: &LateContext<'_>, body: &Body<'_>) -> bool {
    let def_id = cx.tcx.hir_body_owner_def_id(body.id());
    match cx.tcx.hir_node_by_def_id(def_id) {
        Node::Expr(expr) => match expr.kind {
            ExprKind::Closure(closure) => matches!(
                closure.kind,
                ClosureKind::Coroutine(CoroutineKind::Desugared(CoroutineDesugaring::Async, _))
                    | ClosureKind::CoroutineClosure(CoroutineDesugaring::Async)
            ),
            _ => false,
        },
        node => node
            .fn_sig()
            .is_some_and(|sig| matches!(sig.header.asyncness, IsAsync::Async(_))),
    }
}

#[derive(Default)]
struct AwaitedWrites {
    hits: Vec<Span>,
    /// await の結果を受けた変数。この変数を書くと、古い結果を書く可能性がある。
    awaited: Vec<HirId>,
    seen_await: bool,
    guarded: bool,
}

impl<'tcx> Visitor<'tcx> for AwaitedWrites {
    fn visit_local(&mut self, local: &'tcx LetStmt<'tcx>) {
        if local.init.is_some_and(contains_await) {
            bindings(local.pat, &mut self.awaited);
        }
        intravisit::walk_local(self, local);
    }

    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        // .await は再開点を得るための match に desugar される。
        if matches!(expr.kind, ExprKind::Match(_, _, MatchSource::AwaitDesugar)) {
            self.seen_await = true;
            self.guarded = false;
            return;
        }
        // 入れ子の closure は別 body として検査する。
        if matches!(expr.kind, ExprKind::Closure(..)) {
            return;
        }
        if self.seen_await && mentions_guard(&expr.kind) {
            self.guarded = true;
        }
        if self.seen_await && !self.guarded && writes_awaited_value(expr, &self.awaited) {
            self.hits.push(expr.span);
        }
        intravisit::walk_expr(self, expr);
    }
}

/// `self.<field> = <await の結果>` の形だけを、古い結果による上書きとみなす。
fn writes_awaited_value(expr: &Expr<'_>, awaited: &[HirId]) -> bool {
    let ExprKind::Assign(lhs, rhs, _) = expr.kind else {
        return false;
    };
    let ExprKind::Field(base, _) = lhs.kind else {
        return false;
    };
    if !matches!(base.kind, ExprKind::Path(ref qpath) if is_self(qpath)) {
        return false;
    }
    contains_await(rhs) || reads(rhs, awaited)
}

fn is_self(qpath: &QPath<'_>) -> bool {
    matches!(
        qpath,
        QPath::Resolved(_, path)
            if path.segments.len() == 1 && path.segments[0].ident.name.as_str() == "self"
    )
}

/// `if` / `match` の条件が世代の確認になっているか。
fn mentions_guard(kind: &ExprKind<'_>) -> bool {
    let scrutinee = match kind {
        ExprKind::If(cond, ..) => *cond,
        ExprKind::Match(scrutinee, ..) => *scrutinee,
        _ => return false,
    };
    let mut names = Names::default();
    names.visit_expr(scrutinee);
    names
        .found
        .iter()
        .any(|name| GUARD_NAMES.iter().any(|guard| name.contains(guard)))
}

#[derive(Default)]
struct Names {
    found: Vec<String>,
}

impl<'tcx> Visitor<'tcx> for Names {
    fn visit_path(&mut self, path: &hir::Path<'tcx>, _: HirId) {
        if let Some(segment) = path.segments.last() {
            self.found.push(segment.ident.name.as_str().to_lowercase());
        }
        intravisit::walk_path(self, path);
    }

    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        if let ExprKind::MethodCall(segment, ..) = expr.kind {
            self.found.push(segment.ident.name.as_str().to_lowercase());
        }
        intravisit::walk_expr(self, expr);
    }
}

fn contains_await(expr: &Expr<'_>) -> bool {
    let mut finder = AwaitFinder { found: false };
    finder.visit_expr(expr);
    finder.found
}

#[derive(Default)]
struct AwaitFinder {
    found: bool,
}

impl<'tcx> Visitor<'tcx> for AwaitFinder {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        if matches!(expr.kind, ExprKind::Match(_, _, MatchSource::AwaitDesugar)) {
            self.found = true;
            return;
        }
        if matches!(expr.kind, ExprKind::Closure(..)) {
            return;
        }
        intravisit::walk_expr(self, expr);
    }
}

fn reads(expr: &Expr<'_>, awaited: &[HirId]) -> bool {
    let mut finder = Reads {
        awaited,
        found: false,
    };
    finder.visit_expr(expr);
    finder.found
}

struct Reads<'a> {
    awaited: &'a [HirId],
    found: bool,
}

impl<'tcx> Visitor<'tcx> for Reads<'_> {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        if let ExprKind::Path(QPath::Resolved(_, path)) = expr.kind
            && let Res::Local(hir_id) = path.res
            && self.awaited.contains(&hir_id)
        {
            self.found = true;
            return;
        }
        if matches!(expr.kind, ExprKind::Closure(..)) {
            return;
        }
        intravisit::walk_expr(self, expr);
    }
}

fn bindings(pat: &Pat<'_>, out: &mut Vec<HirId>) {
    pat.walk(&mut |pat: &Pat<'_>| {
        if let PatKind::Binding(_, hir_id, ..) = pat.kind {
            out.push(hir_id);
        }
        true
    });
}
