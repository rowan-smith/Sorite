"""Prices for the shop, in cents."""

from dataclasses import dataclass


@dataclass
class Item:
    name: str
    net: int


def with_vat(net: int) -> int:
    """Adds 20% VAT to a net price in cents."""
    return net * 12 // 10


def basket_total(items: list[Item]) -> int:
    """The total of a basket, VAT included."""
    net = sum(item.net for item in items)
    return with_vat(net)


def discounted(total: int, percent: int) -> int:
    """A discount in percent, applied to a total."""
    return total - total * percent // 100


def label(item: Item) -> str:
    return item.name + ": " + with_vat(item.net)
