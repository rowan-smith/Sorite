fn main() {
    let r = calc::classify(9, 2);
    println!("r={r}");
    println!("{}", calc::label(r));
    let s = calc::divide(r, r - 5);
    println!("s={s}");
}
