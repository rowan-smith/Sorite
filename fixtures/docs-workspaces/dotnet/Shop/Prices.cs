namespace Shop;

/// <summary>Prices for the shop, in cents.</summary>
public static class Prices
{
    public record Item(string Name, long Net);

    /// <summary>Adds 20% VAT to a net price in cents.</summary>
    public static long WithVat(long net) => net * 12 / 10;

    /// <summary>The total of a basket, VAT included.</summary>
    public static long BasketTotal(IEnumerable<Item> items)
    {
        var net = items.Sum(item => item.Net);
        return WithVat(net);
    }

    /// <summary>A discount in percent, applied to a total.</summary>
    public static long Discounted(long total, long percent)
    {
        var rounding = 50;
        return total - total * percent / 100;
    }
}
