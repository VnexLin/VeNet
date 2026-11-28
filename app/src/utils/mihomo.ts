// M0 prototype: generate a mihomo config fragment that bonds by connection
// using mihomo itself (PROJECT_PLAN §7 M0). Pure function, no side effects.
import { parse, stringify } from "yaml";

export const DIRECT_GROUP = "并线直连";
export const PROXY_GROUP = "并线代理";

export interface MihomoInput {
  /** Current friendly names of the registered adapters (mihomo `interface-name`). */
  interfaces: string[];
  /** Optional: a `proxies:` block, a whole config, or a bare list of nodes. */
  proxiesText: string;
  /** Health-check URL for direct outbounds (must be reachable without a proxy). */
  directUrl: string;
  /** Health-check URL for proxy nodes. */
  proxyUrl: string;
  intervalSecs: number;
}

export interface MihomoOutput {
  yaml: string;
  warnings: string[];
  nodeCount: number;
}

type Node = Record<string, unknown> & { name: string; type: string };

/** Protocols that multiplex every connection into one: they cannot be bonded. */
const MUX_TYPES = new Set(["hysteria", "hysteria2", "tuic"]);

function readNodes(text: string): Node[] {
  if (!text.trim()) return [];
  let doc: unknown;
  try {
    doc = parse(text);
  } catch (e) {
    throw new Error(`代理节点 YAML 解析失败：${e instanceof Error ? e.message : String(e)}`);
  }
  const list = Array.isArray(doc)
    ? doc
    : doc && typeof doc === "object" && Array.isArray((doc as Record<string, unknown>).proxies)
      ? ((doc as Record<string, unknown>).proxies as unknown[])
      : null;
  if (!list) throw new Error("没有找到代理节点：请粘贴 proxies: 段落或节点列表");
  return list.filter(
    (n): n is Node =>
      !!n && typeof n === "object" && typeof (n as Node).name === "string" && typeof (n as Node).type === "string",
  );
}

export function generateMihomo(input: MihomoInput): MihomoOutput {
  const ifaces = [...new Set(input.interfaces.map((s) => s.trim()).filter(Boolean))];
  if (ifaces.length === 0) throw new Error("请至少选择一张已注册且在线的网卡");

  const warnings: string[] = [];
  if (ifaces.length < 2) warnings.push("只选择了一张网卡，生成的配置不会叠加带宽。");

  const nodes = readNodes(input.proxiesText);
  const proxies: Record<string, unknown>[] = ifaces.map((i) => ({
    name: `直连@${i}`,
    type: "direct",
    "interface-name": i,
  }));

  const bondedNodes: string[] = [];
  for (const node of nodes) {
    const smux = node.smux as { enabled?: boolean } | undefined;
    if (MUX_TYPES.has(node.type.toLowerCase()) || smux?.enabled) {
      warnings.push(`节点“${node.name}”使用多路复用（${smux?.enabled ? "smux" : node.type}），所有流量在一个连接里，无法并线。`);
    }
    if ("dialer-proxy" in node) {
      warnings.push(`节点“${node.name}”设置了 dialer-proxy，interface-name 可能不生效。`);
    }
    for (const i of ifaces) {
      const name = `${node.name}@${i}`;
      proxies.push({ ...node, name, "interface-name": i });
      bondedNodes.push(name);
    }
  }

  const health = { url: input.directUrl, interval: input.intervalSecs, lazy: false };
  const groups: Record<string, unknown>[] = [
    {
      name: DIRECT_GROUP,
      type: "load-balance",
      strategy: "consistent-hashing",
      ...health,
      proxies: ifaces.map((i) => `直连@${i}`),
    },
  ];
  if (bondedNodes.length) {
    groups.push({
      name: PROXY_GROUP,
      type: "load-balance",
      strategy: "consistent-hashing",
      url: input.proxyUrl,
      interval: input.intervalSecs,
      lazy: false,
      proxies: bondedNodes,
    });
  }

  const rules = [
    // Anti-loop insurance for when VeNet's own core runs alongside mihomo TUN.
    "PROCESS-NAME,venet-core.exe,DIRECT",
    `GEOIP,CN,${DIRECT_GROUP}`,
    bondedNodes.length ? `MATCH,${PROXY_GROUP}` : `MATCH,${DIRECT_GROUP}`,
  ];

  const header = [
    "# 由 VeNet 生成的 mihomo 并线配置片段（M0 原型）",
    `# 网卡：${ifaces.join("、")}。网卡名称变化（如 Ethernet → Ethernet 2）后需要重新生成。`,
    "# 用法：把 proxies / proxy-groups 合并进配置，rules 放在原有规则最前面",
    "#      （Clash Verge：订阅右键 → 扩展配置 / 扩展脚本）。",
    "# consistent-hashing 按目标粘滞：同一目标固定走一条线，不同目标分散到多条线。",
    bondedNodes.length ? "" : "# 没有提供代理节点：所有流量走并线直连。粘贴节点后会额外生成“并线代理”组。",
  ]
    .filter(Boolean)
    .join("\n");

  const body = stringify({ proxies, "proxy-groups": groups, rules }, { lineWidth: 0 });
  return { yaml: `${header}\n${body}`, warnings, nodeCount: nodes.length };
}
