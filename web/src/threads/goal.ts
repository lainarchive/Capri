export function parseGoalCommand(input: string): string | null {
  const match = input.match(/^\/goal(?:\s+(.*))?$/is);
  return match ? (match[1] ?? "").trim() : null;
}

export function parseDagCommand(input: string): string | null {
  const match = input.match(/^\/dag(?:\s+(.*))?$/is);
  return match ? (match[1] ?? "").trim() || null : null;
}
