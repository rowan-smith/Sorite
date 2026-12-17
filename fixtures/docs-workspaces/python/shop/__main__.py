from shop.prices import Item, basket_total

basket = [Item("tea", 1250), Item("biscuits", 2034)]
print(f"Total: {basket_total(basket) / 100:.2f}")
