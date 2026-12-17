using Shop;

var basket = new[] { new Prices.Item("tea", 1250), new Prices.Item("biscuits", 2034) };
var total = Prices.BasketTotal(basket);
Console.WriteLine($"Total: {total / 100}.{total % 100:00}");
