import { run } from "./app";

export function View() {
  return <Badge value={run()} />;
}

function Badge({ value }: { value: number }) {
  return <span>{value}</span>;
}
