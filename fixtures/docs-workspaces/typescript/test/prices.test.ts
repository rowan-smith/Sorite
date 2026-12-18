import { expect, test } from "vitest";
import { basketTotal, discounted, withVat } from "../src/prices.js";

test("adds VAT", () => {
  expect(withVat(1000)).toBe(1200);
});

test("totals a basket", () => {
  expect(basketTotal([{ name: "tea", net: 500 }, { name: "cake", net: 250 }])).toBe(900);
});

test("a discount rounds down", () => {
  expect(discounted(999, 10)).toBe(899);
});
