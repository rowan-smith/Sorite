using Shop.Core;

var r = Pricing.Classify(9, 2);
System.Console.WriteLine($"r={r}");
System.Console.WriteLine(Pricing.Label(r));
var s = Pricing.Divide(r, r - 5);
System.Console.WriteLine($"s={s}");
