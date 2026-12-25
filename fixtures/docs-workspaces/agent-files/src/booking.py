"""Book a berth."""

BERTH_PENCE = 2_500


def price(nights: int) -> int:
    """The price of a stay, in pence."""
    return nights * BERTH_PENCE
