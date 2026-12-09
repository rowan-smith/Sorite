use editor_view::testing::Lines;
use editor_view::{Action, Colors, Motion, Shared, Style, View};

#[test]
fn probe() {
    let src = Lines::new("ab \"שלום\" cd");
    let mut sh = Shared::new(Style::new(15.0), Colors::default());
    let mut view = View::new();
    let mut seen = vec![];
    for _ in 0..16 {
        view.act(&mut sh, &src, Action::Move(Motion::Right, false));
        seen.push(view.selections()[0].head.byte);
    }
    eprintln!("right: {seen:?}");
    let mut seen = vec![];
    for _ in 0..16 {
        view.act(&mut sh, &src, Action::Move(Motion::Left, false));
        seen.push(view.selections()[0].head.byte);
    }
    eprintln!("left: {seen:?}");
}
