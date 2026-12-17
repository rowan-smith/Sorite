select c.name, sum(o.total) as spent
from app.orders o
join app.customer c on c.id = o.customer_id
group by c.name
