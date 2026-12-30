import { useEffect, useRef } from 'react';

import { dialogOpen } from './returnFocus';

export function useHeadingFocus(pathname: string | undefined) {
  const last = useRef<string | undefined>(undefined);
  useEffect(() => {
    if (pathname === undefined || last.current === pathname) return;
    const first = last.current === undefined;
    const announce = () => {
      const heading = document.querySelector<HTMLElement>('main h1');
      if (!heading?.textContent || dialogOpen()) return false;
      document.title = `${heading.textContent} · sewa`;
      if (!first) {
        heading.tabIndex = -1;
        heading.focus({ preventScroll: true });
      }
      last.current = pathname;
      return true;
    };
    if (announce()) return;
    const observer = new MutationObserver(() => {
      if (announce()) observer.disconnect();
    });
    observer.observe(document.body, { childList: true, subtree: true, characterData: true });
    return () => observer.disconnect();
  }, [pathname]);
}
