import type { RouteChange, RouteRule } from "./RuleEditor";
import type { SubscriptionAction, SubscriptionInfo } from "./Subscriptions";
import type { ConnectionInfo } from "./Connections";
import type { DiagnosticsInfo } from "./Diagnostics";

export type Profile = "default" | "work" | "games" | "browser";
export type Theme = Record<
  "bg" | "surface" | "line" | "text" | "muted",
  number
>;
export type Group = "Default" | "VPN";
export type Mode = "Off" | "Proxy" | "TUN";
export type Action = "direct" | "proxy" | "block";
export type Sharing = { address: string; port: number; username: string };
export type Rule = {
  node?: string;
  id: string;
  target: string;
  action: Action;
};
export type NodeInfo = {
  favorite: boolean;
  id: string;
  name: string;
  protocol: string;
  group: Group;
  tags: string[];
  ping: number | null;
  traffic: number;
};
export type Snapshot = {
  policy: { sites: Record<string, string>; pool: string[] };
  link: null | { name: string; address: string | null; prefix: number | null };
  networks: Record<string, Profile>;
  sharing: Sharing | null;
  killSwitch: boolean;
  guarded: boolean;
  profile: Profile;
  profiles: {
    profile: Profile;
    selected: string | null;
    rules: number;
    routes: number;
    autoFailover: boolean;
  }[];
  theme: Theme;
  routes: RouteRule[];
  subscriptions: SubscriptionInfo[];
  diagnostics: DiagnosticsInfo;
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
    connections: ConnectionInfo[];
  };
};
export type Change =
  | { kind: "balance"; ids: string[] }
  | { kind: "autoRoute" | "forgetSite"; domain: string }
  | { kind: "network"; name: string; profile: Profile | null }
  | { kind: "killSwitch"; enabled: boolean }
  | {
      kind: "sharing";
      settings:
        | (Sharing & { network: string; prefix: number; password: string })
        | null;
    }
  | { kind: "favorite"; id: string; enabled: boolean }
  | { kind: "profile" | "copyProfile"; profile: Profile }
  | { kind: "theme"; theme: Theme }
  | { kind: "route"; action: RouteChange }
  | { kind: "subscription"; action: SubscriptionAction }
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
