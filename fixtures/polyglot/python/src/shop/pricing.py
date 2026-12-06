def with_vat(net: float) -> float:
    """Adds 20% VAT to a net price."""
    return net * 1.2


def classify(a, b):
    c = a * 2 - b
    if c > 10:
        return c // 3
    d = c % 4
    return d


def divide(a, b):
    q = a // b
    return q


def label(n):
    text = f"n={n}"
    return text
