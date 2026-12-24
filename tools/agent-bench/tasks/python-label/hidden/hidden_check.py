from shop.prices import Item, label, with_vat

assert label(Item("tea", 500)) == "tea: 6.00"
assert label(Item("cake", 2034)) == "cake: 24.40"
assert label(Item("free", 0)) == "free: 0.00"
assert with_vat(1000) == 1200
