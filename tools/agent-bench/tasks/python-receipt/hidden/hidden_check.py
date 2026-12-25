import subprocess
import sys

from shop.prices import Item
from shop.receipt import receipt

basket = [Item("tea", 1250), Item("biscuits", 2034)]
assert receipt(basket, 0) == "tea        15.00\nbiscuits   24.40\nTotal      39.40", receipt(basket, 0)
assert receipt(basket, 10) == (
    "tea        15.00\nbiscuits   24.40\nDiscount   -3.94\nTotal      35.46"
), receipt(basket, 10)
# The total is of the basket: 33 + 33 cents net are 79 with VAT, not 39 + 39.
assert receipt([Item("a", 33), Item("b", 33)], 0).splitlines()[-1] == "Total       0.79"
assert receipt([], 0) == "Total       0.00"
shown = subprocess.run([sys.executable, "-m", "shop"], capture_output=True, text=True, check=True).stdout
assert shown.rstrip("\n") == receipt(basket, 0), shown
