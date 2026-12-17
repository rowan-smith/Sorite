create table app.customer (
    id int primary key,
    name text not null,
    email text unique
);

create table app.orders (
    id int primary key,
    customer_id int references app.customer (id),
    placed_at timestamptz not null,
    status text not null default 'open',
    total numeric(10, 2)
);
