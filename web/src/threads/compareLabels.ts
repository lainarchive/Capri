import type { ModelProvider } from "../lib/protocol";

export interface CompareRouteLabel {
  provider: string;
  model: string;
}

export function compareProviderLabel(providers: readonly ModelProvider[], id: string): string {
  const provider = providers.find((candidate) => candidate.slug === id || candidate.id === id);
  if (!provider) return id;
  const name = provider.name.trim() || provider.slug;
  const duplicates = providers.filter((candidate) => candidate.name.trim().toLocaleLowerCase() === name.toLocaleLowerCase());
  if (duplicates.length < 2) return name;
  let host = "";
  try {
    host = new URL(provider.base_url ?? "").host.replace(/^www\./i, "");
  } catch {
    host = "";
  }
  return `${name} · ${host || provider.slug}`;
}

export function compareRouteLabel(route: CompareRouteLabel, providers: readonly ModelProvider[]): string {
  return `${compareProviderLabel(providers, route.provider)} · ${route.model}`;
}
