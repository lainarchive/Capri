import { Bot, MessagesSquare, Moon, Search, Settings, SquarePen, Sun } from 'lucide-react';
import { isMac } from '@/lib/utils';
import { Button } from './ui';

export function Rail({ dark, onNew, onSearch, onSettings, onTheme }: {
  dark: boolean;
  onNew: () => void;
  onSearch: () => void;
  onSettings: () => void;
  onTheme: () => void;
}) {
  const item = 'h-9 w-9 rounded-[10px]';
  return (
    <nav className="flex w-12 shrink-0 flex-col items-center gap-1 pb-3 pt-1" aria-label="App">
      <Button variant="quiet" size="icon" className={item} aria-label="New thread" title={`New thread (${isMac ? '⌃⌥N' : 'Alt+N'})`} onClick={onNew}>
        <SquarePen size={17} />
      </Button>
      <Button variant="quiet" size="icon" className={item} aria-label="Search threads" title="Search (Ctrl K)" onClick={onSearch}>
        <Search size={17} />
      </Button>
      <Button variant="quiet" size="icon" className={`${item} bg-raised text-fg`} aria-label="Threads" aria-current="page">
        <MessagesSquare size={17} />
      </Button>
      <Button variant="quiet" size="icon" className={item} aria-label="Agents and endpoints" onClick={onSettings}>
        <Bot size={17} />
      </Button>
      <div className="mt-auto grid gap-1">
        <Button variant="quiet" size="icon" className={item} aria-label={dark ? 'Use light theme' : 'Use dark theme'} onClick={onTheme}>
          {dark ? <Sun size={17} /> : <Moon size={17} />}
        </Button>
        <Button variant="quiet" size="icon" className={item} aria-label="Settings" title="Settings (Ctrl ,)" onClick={onSettings}>
          <Settings size={17} />
        </Button>
      </div>
    </nav>
  );
}
