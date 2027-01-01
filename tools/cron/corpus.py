"""Schedules to ask the schedulers about: some by hand, most made up from a seed."""
import random, sys
kind, count, seed = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
r = random.Random(seed)
MON = "jan feb mar apr may jun jul aug sep oct nov dec".split()
DOW = "sun mon tue wed thu fri sat".split()
quartz = kind == "quartz"
def value(lo, hi, names):
    if r.random() < .03: return str(hi + r.randint(1, 3))
    if lo and r.random() < .02: return str(lo - 1)
    v = r.randint(lo, hi)
    if names and r.random() < .4:
        n = names[min(v - lo, len(names) - 1)]
        return r.choice([n, n.upper(), n.title()])
    return str(v)
def piece(lo, hi, names):
    k = r.random()
    if k < .5: return value(lo, hi, names)
    if k < .75:
        a, b = value(lo, hi, names), value(lo, hi, names)
        if a.isdigit() and b.isdigit() and int(a) > int(b) and r.random() < .7: a, b = b, a
        return f"{a}-{b}" + (f"/{r.randint(1, 9)}" if r.random() < .3 else "")
    if k < .9: return f"*/{r.choice([1, 2, 3, 4, 5, 7, 10, 15, 20, hi, hi + 1, 0][:11])}"
    return f"{value(lo, hi, None)}/{r.randint(1, 20)}"
def field(lo, hi, names=None, star=.35, one=.3):
    k = r.random()
    if k < star: return "*"
    if k < star + one: return value(lo, hi, names)
    return ",".join(piece(lo, hi, names) for _ in range(r.choice([1, 1, 1, 2, 3])))
def dom():
    k = r.random()
    if k < .12: return r.choice(["L", "LW", "l", "L-1", "L-3", "L-10"])
    if k < .2: return f"{r.randint(1, 31)}W"
    if k < .25: return f"{r.randint(1, 28)},L"
    return field(1, 31, None, .2)
def dow():
    k = r.random()
    if k < .1: return f"{r.randint(1, 7)}L"
    if k < .15: return f"{r.choice(DOW).upper()}L"
    if k < .3: return f"{r.choice(DOW + list('1234567'))}#{r.randint(1, 5)}"
    return field(1, 7, DOW, .2)
for _ in range(count):
    f = [field(0, 59, None, .1, .5), field(0, 23, None, .3, .4)]
    if quartz:
        days = ("?", dow()) if r.random() < .5 else (dom(), "?")
        if r.random() < .03: days = (days[1], days[1])
        f = [r.choice(["0", "0", "0", "30", "*/15", "0,30"])] + f + [days[0], field(1, 12, MON, .6), days[1]]
        if r.random() < .15: f.append(r.choice(["*", "2028", "2027-2030", "2028/2", "2029,2031", "1969"]))
    else:
        f += [field(1, 31, None, .5), field(1, 12, MON, .6), field(0, 6, DOW, .5)]
        if kind == "kubernetes" and r.random() < .1: f[r.choice([2, 4])] = "?"
    print(" ".join(f))
