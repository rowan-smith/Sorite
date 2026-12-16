SELECT c.Region, p.Category, COUNT_BIG(*) AS Lines, SUM(l.Quantity * p.Price) AS Revenue
FROM dbo.Orders AS o
JOIN dbo.Customers AS c ON c.CustomerId = o.CustomerId
JOIN dbo.OrderLines AS l ON l.OrderId = o.OrderId
JOIN dbo.Products AS p ON p.ProductId = l.ProductId
WHERE o.Placed >= '2026-01-01' AND c.Segment = 'trade'
GROUP BY c.Region, p.Category
ORDER BY Revenue DESC;
