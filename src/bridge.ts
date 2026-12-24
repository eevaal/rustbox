export type Group = "Default" | "VPN";
export type Mode = "Off" | "Proxy" | "TUN";
export type Action = "direct" | "proxy" | "block";
export type Rule = { id: string; target: string; action: Action };
export type NodeInfo = {
  id: string;
  name: string;
  protocol: string;
  group: Group;
  tags: string[];
  ping: number | null;
  traffic: number;
};
export type Snapshot = {
  autoFailover: boolean;
  lightweight: boolean;
  health: string | null;
  history: [ageMs: number, rx: number, tx: number][];
  version: string;
  nodes: NodeInfo[];
  selected: string | null;
  mode: Mode;
  rules: Rule[];
  logs: string[];
  error: string | null;
  stats: null | {
    rx: number;
    tx: number;
    down: number;
    up: number;
    connections: {
      id: string;
      path: string;
      host: string;
      down: number;
      up: number;
    }[];
  };
};
export type Change =
  | { kind: "autoFailover" | "lightweight"; enabled: boolean }
  | { kind: "recover" }
  | { kind: "mode"; mode: Mode }
  | { kind: "select" | "remove" | "deleteRule"; id: string }
  | { kind: "saveRule"; rule: Rule }
  | { kind: "import"; group: Group; url: string | null };
export type Update = (change: Change) => Promise<boolean>;

export function bytes(n: number) {
  const units = ["Б", "КБ", "МБ", "ГБ", "ТБ"];
  let index = 0;
  while (n >= 1024 && index < units.length - 1) {
    n /= 1024;
    index++;
  }
  return n.toFixed(index && n < 100 ? 1 : 0) + " " + units[index];
}
