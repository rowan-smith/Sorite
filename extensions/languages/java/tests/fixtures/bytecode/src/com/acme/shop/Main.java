package com.acme.shop;

public class Main {
    public static void main(String[] args) {
        Cart cart = new Cart();
        cart.add("apple", 3);
        Runnable r = () -> System.out.println(cart.safeDivide(1, 0));
        r.run();
    }
}
