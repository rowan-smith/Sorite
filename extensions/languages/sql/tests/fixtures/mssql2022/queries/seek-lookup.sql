SELECT o.OrderId, o.Placed, o.Total
FROM dbo.Orders AS o
WHERE o.CustomerId = 4242
ORDER BY o.Placed;
