DECLARE @last bigint;
SELECT @last = MAX(x.rn)
FROM (SELECT ROW_NUMBER() OVER (ORDER BY l.Quantity, l.ProductId, l.OrderId) AS rn
      FROM dbo.OrderLines AS l) AS x
OPTION (MAX_GRANT_PERCENT = 0, MAXDOP 1);
