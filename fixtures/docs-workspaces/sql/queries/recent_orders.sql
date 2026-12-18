-- Orders placed in the last week, with their customer.
select c.name, o.total
from app.orders o
join app.customer c on c.id = o.customer_id
where o.placed_at > now() - interval '7 days'
  and o.status = 'open;
