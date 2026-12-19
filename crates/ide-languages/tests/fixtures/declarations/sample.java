package shop.orders;

public class Order {
    private int total;
    public static final int LIMIT = 10;

    public Order(int id) {}

    protected void add(int amount) {
        total += amount;
    }

    static class Line {}
}

interface Priced {
    int price();
}

enum State { OPEN, CLOSED }

record Money(long cents) {}
