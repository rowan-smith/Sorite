namespace Shop.Orders;

public class Order
{
    private int total;
    public int Id { get; set; }
    public Order(int id) { Id = id; }
    internal void Add(int amount) { total += amount; }
    public event System.EventHandler Changed;
}

public record Line(string Sku);

struct Money { }

public interface IPriced
{
    int Price();
}

enum State { Open, Closed }

public delegate void Notify(string message);
