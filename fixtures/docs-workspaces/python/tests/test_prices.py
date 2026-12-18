from shop.prices import Item, basket_total, discounted, with_vat


def test_adds_vat():
    assert with_vat(1000) == 1200


def test_totals_a_basket():
    assert basket_total([Item("tea", 500), Item("cake", 250)]) == 900


def test_a_discount_rounds_down():
    assert discounted(999, 10) == 899
