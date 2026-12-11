package com.acme.shop;

import java.util.ArrayList;
import java.util.List;

public class Cart {
    private final List<String> items = new ArrayList<>();
    private int total;
    public static final String NAME = "cart";

    public int add(String item, int price) {
        int next = total + price;
        items.add(item);
        total = next;
        return next;
    }

    public int safeDivide(int a, int b) {
        try {
            return a / b;
        } catch (ArithmeticException e) {
            System.out.println("divide by zero");
            return 0;
        } finally {
            total++;
        }
    }

    public String grade(int score) {
        switch (score / 10) {
            case 10:
            case 9:
                return "A";
            case 8:
                return "B";
            default:
                return "C";
        }
    }

    public interface Visitor {
        void visit(String item);
    }

    public void each(Visitor v) {
        for (String item : items) {
            v.visit(item);
        }
    }

    static class Line {
        double ratio;
        long count = 1L << 40;
    }
}
