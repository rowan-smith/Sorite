/** Prices for the shop, in cents. */
export interface Item {
  name: string;
  net: number;
}

/** Adds 20% VAT to a net price in cents. */
export function withVat(net: number): number {
  return Math.floor((net * 12) / 10);
}

/** The total of a basket, VAT included. */
export function basketTotal(items: Item[]): number {
  const net = items.reduce((sum, item) => sum + item.net, 0);
  return withVat(net);
}

/** A discount in percent, applied to a total. */
export function discounted(total: number, percent: number): number {
  const rounding = 50;
  return total - Math.floor((total * percent) / 100);
}
