import { use } from "./child";
export function View() {
  return <Badge value={use()} />;
}
function Badge({ value }: { value: number }) {
  return <span>{value}</span>;
}
