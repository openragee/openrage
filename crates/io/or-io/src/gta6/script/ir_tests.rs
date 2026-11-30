use super::*;

#[test]
fn a_walk_visits_every_expression_and_may_rewrite_from_the_inside_out() {
    let p0 = || Expr::Var(Var::Param(0));
    let mut e = Expr::binary(
        BinOp::Add,
        Expr::cast(Scalar::I32, p0()),
        Expr::Cell {
            base: Box::new(Expr::Cells(vec![p0(), Expr::Const(Const::i32(7))])),
            index: 1,
        },
    );
    let mut seen = 0;
    let mut params = 0;
    e.walk(&mut |x| {
        seen += 1;
        params += usize::from(*x == p0());
    });
    assert_eq!((seen, params), (7, 2));

    // Children are rewritten before the expression that holds them is offered.
    let mut order = Vec::new();
    e.walk_mut(&mut |x| {
        if *x == p0() {
            *x = Expr::Var(Var::Local(5));
        }
        order.push(matches!(x, Expr::Binary { .. }));
    });
    assert_eq!(order.last(), Some(&true));
    let mut locals = 0;
    e.walk(&mut |x| locals += usize::from(*x == Expr::Var(Var::Local(5))));
    assert_eq!(locals, 2);
}
