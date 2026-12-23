using System;
using System.Collections.Generic;

namespace Model;

public sealed class Line
{
    public int Quantity { get; set; }
}

/// <summary>One order of the shop.</summary>
public partial class Order
{
    public int Id { get; set; }
    public string Customer { get; set; } = "";
    public decimal Total { get; set; }
    public List<Line> Lines { get; } = new List<Line>();
}

public interface IPriced
{
    decimal Price();
}

public partial class Order : IPriced
{
    public decimal Price() => Total;
}

public sealed class RushOrder : Order
{
    public DateTime Due { get; set; }
}
