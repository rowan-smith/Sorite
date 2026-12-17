// Prices for the shop, in cents.
#pragma once

#include <string>
#include <vector>

struct Item {
    std::string name;
    long net;
};

// Adds 20% VAT to a net price in cents.
long with_vat(long net);

// The total of a basket, VAT included.
long basket_total(const std::vector<Item>& items);

// A discount in percent, applied to a total.
long discounted(long total, long percent);
