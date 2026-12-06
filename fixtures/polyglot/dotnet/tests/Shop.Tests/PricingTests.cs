using Shop.Core;
using Xunit;

namespace Shop.Tests;

public class PricingTests
{
    [Fact]
    public void AddsVat() => Assert.Equal(12m, Pricing.WithVat(10m));

    [Fact]
    public void Classifies() => Assert.Equal(5, Pricing.Classify(9, 2));
}
