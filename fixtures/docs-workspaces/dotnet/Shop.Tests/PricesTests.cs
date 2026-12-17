using Shop;
using Xunit;

public class PricesTests
{
    [Fact]
    public void AddsVat() => Assert.Equal(1200, Prices.WithVat(1000));

    [Fact]
    public void TotalsABasket() =>
        Assert.Equal(900, Prices.BasketTotal([new Prices.Item("tea", 500), new Prices.Item("cake", 250)]));

    [Fact]
    public void ADiscountRoundsDown() => Assert.Equal(899, Prices.Discounted(999, 10));
}
