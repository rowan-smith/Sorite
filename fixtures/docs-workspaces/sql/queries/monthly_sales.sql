/* Sales per month and region,
   for orders that were not cancelled. */
WITH sales AS (
    SELECT date_trunc('month', o.placed_at) AS month,
           c.region,
           o.total * 1.2 AS total
    FROM app.orders AS o
    JOIN app.customer AS c ON c.id = o.customer_id
    WHERE o.status <> 'cancelled'
      AND o.placed_at >= :since
)
SELECT month, region, count(*) AS orders, sum(total) AS total
FROM sales
GROUP BY month, region
HAVING sum(total) > 1000
ORDER BY month DESC, total DESC; -- newest first
