using Microsoft.EntityFrameworkCore;
using Microsoft.EntityFrameworkCore.Design;
namespace Shop;
public class Tea { public int Id { get; set; } public string Name { get; set; } = ""; public decimal Price { get; set; } public List<Tag> Tags { get; } = []; public Origin Origin { get; set; } = new(); }
public class GreenTea : Tea { public int Steeps { get; set; } }
public class Origin { public string Country { get; set; } = ""; }
public class Tag { public int Id { get; set; } public string Text { get; set; } = ""; public List<Tea> Teas { get; } = []; }
public class Order { public int Id { get; set; } public DateTime At { get; set; } public List<OrderLine> Lines { get; } = []; }
public class OrderLine { public int OrderId { get; set; } public int TeaId { get; set; } public Tea Tea { get; set; } = null!; public Order Order { get; set; } = null!; public int Grams { get; set; } }
public class ShopContext(DbContextOptions<ShopContext> o) : DbContext(o) {
  public DbSet<Tea> Teas => Set<Tea>(); public DbSet<Order> Orders => Set<Order>();
  protected override void OnModelCreating(ModelBuilder b) {
    b.Entity<Tea>().HasIndex(t => t.Name).IsUnique(); b.Entity<GreenTea>(); b.Entity<Tea>().OwnsOne(t => t.Origin);
    b.Entity<OrderLine>().HasKey(l => new { l.OrderId, l.TeaId });
  }
}
public class ShopFactory : IDesignTimeDbContextFactory<ShopContext> {
  public ShopContext CreateDbContext(string[] args) => new(new DbContextOptionsBuilder<ShopContext>().UseSqlite("Data Source=shop.db;Password=hunter2").Options);
}
