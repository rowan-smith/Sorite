export interface Line {
  sku: string;
  quantity: number;
  price: number;
}

export class Cart {
  private lines: Line[] = [];

  add(line: Line): void {
    if (line.quantity <= 0) {
      throw new Error(`bad quantity for ${line.sku}`);
    }
    this.lines.push(line);
  }

  total(): number {
    let sum = 0;
    for (const line of this.lines) {
      sum += line.quantity * line.price;
    }
    return sum;
  }
}
