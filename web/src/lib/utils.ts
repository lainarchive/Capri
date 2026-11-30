import { clsx, type ClassValue } from 'clsx';
import { twMerge } from 'tailwind-merge';

export const isMac = /Mac/.test(navigator.platform);

export function cn(...inputs: ClassValue[]) { return twMerge(clsx(inputs)); }
