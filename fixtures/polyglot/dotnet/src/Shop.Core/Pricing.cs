namespace Shop.Core;

public static class Pricing
{
    /// <summary>Adds 20% VAT to a net price.</summary>
    public static decimal WithVat(decimal net) => net * 1.2m;

    public static int Classify(int a, int b)
    {
        var c = a * 2 - b;
        if (c > 10)
            return c / 3;
        var d = c % 4;
        return d;
    }

    public static int Divide(int a, int b)
    {
        var q = a / b;
        return q;
    }

    public static string Label(int n)
    {
        var text = $"n={n}";
        return text;
    }
}
