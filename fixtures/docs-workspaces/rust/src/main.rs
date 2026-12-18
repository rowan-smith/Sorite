fn main() {
    let basket = [1999, 450, 1200];
    let total = shop::basket_total(&basket);
    let sale = shop::discounted(total, 10);
    println!("Total: {}.{:02}", sale / 100, sale % 100);
}
