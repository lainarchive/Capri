import type { Provider } from '@/api';
import { initials } from '@/lib/format';
import { cn } from '@/lib/utils';

export function Monogram({ provider, name, size = 22, lead }: { provider?: Provider; name?: string; size?: number; lead?: boolean }) {
  const label = initials(provider?.name ?? name ?? '?');
  return (
    <span
      aria-hidden
      style={{ width: size, height: size, fontSize: size * 0.42 }}
      className={cn(
        'inline-flex shrink-0 items-center justify-center rounded-[6px] border font-mono font-semibold tracking-tight',
        lead ? 'border-transparent bg-accent text-accent-fg' : 'border-line bg-raised text-fg',
      )}
    >
      {label}
    </span>
  );
}
