SELECT COUNT_BIG(*) AS Orders, SUM(o.Total) AS Total
FROM dbo.Orders AS o
WHERE o.Status = 3 AND o.Placed >= '2026-05-20';
