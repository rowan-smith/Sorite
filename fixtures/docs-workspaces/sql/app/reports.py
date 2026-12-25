"""Reports over the shop's database."""

import re

# language=regex
ORDER_NUMBER = re.compile(r"^(?P<year>\d{4})-(?P<serial>[0-9A-F]{6,})$")

# language=sql dialect=postgresql
TOP_CUSTOMERS = """
    -- Customers by what they spent, this year only.
    SELECT c.name, sum(o.total) AS spent
    FROM app.orders AS o
    JOIN app.customer AS c ON c.id = o.customer_id
    WHERE o.placed_at >= DATE '2026-01-01'
      AND o.status <> 'cancelled'
    GROUP BY c.name
    HAVING sum(o.total) > $1
    ORDER BY spent DESC
    LIMIT 20
"""
