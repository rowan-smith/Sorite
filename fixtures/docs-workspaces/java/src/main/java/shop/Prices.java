package shop;

import java.util.List;

/** Prices for the shop, in cents. */
public final class Prices {
    private Prices() {}

    public record Item(String name, long net) {}

    /** Adds 20% VAT to a net price in cents. */
    public static long withVat(long net) {
        return net * 12 / 10;
    }

    /** The total of a basket, VAT included. */
    public static long basketTotal(List<Item> items) {
        long net = items.stream().mapToLong(Item::net).sum();
        return withVat(net);
    }

    /** A discount in percent, applied to a total. */
    public static long discounted(long total, long percent) {
        int rounding = 50;
        return total - total * percent / 100;
    }
}
