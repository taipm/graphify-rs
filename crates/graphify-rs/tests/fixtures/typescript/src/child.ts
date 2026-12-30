import { Base, Named } from "./base";
import DefaultThing from "./def";
import * as ns from "./base";
export class Child extends Base implements Named {
  name = "c";
  label(): string { return this.name; }
  ping(): number { return super.ping() + 1; }
}
export const make = (n: number): Child => new Child();
export function use(): number {
  const c = make(1);
  return c.ping() + ns.inner() + DefaultThing();
}
