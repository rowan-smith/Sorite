package shop;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.util.List;
import org.junit.jupiter.api.Test;

class PricesTest {
    @Test
    void addsVat() {
        assertEquals(1200, Prices.withVat(1000));
    }

    @Test
    void totalsABasket() {
        assertEquals(900, Prices.basketTotal(List.of(new Prices.Item("tea", 500), new Prices.Item("cake", 250))));
    }

    @Test
    void aDiscountRoundsDown() {
        assertEquals(899, Prices.discounted(999, 10));
    }
}
