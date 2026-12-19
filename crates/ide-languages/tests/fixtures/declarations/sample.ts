export namespace Shop {
  export const LIMIT = 10;
}

export class Order {
  private total = 0;
  public id: number;

  constructor(id: number) {
    this.id = id;
  }

  add(amount: number): void {
    this.total += amount;
  }
}

interface Priced {
  price(): number;
  name: string;
}

enum State { Open, Closed }

type Id = number;

function main(): void {}

const helper = () => 1;
