from shop import pricing

r = pricing.classify(9, 2)
print(f"r={r}")
print(pricing.label(r))
s = pricing.divide(r, r - 5)
print(f"s={s}")
