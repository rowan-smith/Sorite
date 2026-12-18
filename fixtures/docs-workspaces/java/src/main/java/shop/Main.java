package shop;

import java.util.List;

public final class Main {
    public static void main(String[] args) {
        var basket = List.of(new Prices.Item("tea", 1250), new Prices.Item("biscuits", 2034));
        long total = Prices.basketTotal(basket);
        System.out.printf("Total: %d.%02d%n", total / 100, total % 100);
    }
}
