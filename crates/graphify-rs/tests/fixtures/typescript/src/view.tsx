import twice from "@lib/math";
import { inc } from "./lib/math";

export function View() {
  return <Badge value={twice(inc(1))} />;
}

function Badge({ value }: { value: number }) {
  return <span>{value}</span>;
}
