import type { ComponentChildren } from 'preact';
import { isInternalClick, navigate } from './hooks';

export function Link({
  href,
  current,
  class: className,
  children,
}: {
  href: string;
  current?: boolean;
  class?: string;
  children: ComponentChildren;
}) {
  return (
    <a
      href={href}
      class={className}
      aria-current={current ? 'page' : undefined}
      onClick={(e) => {
        if (!isInternalClick(e as MouseEvent)) return;
        e.preventDefault();
        navigate(href);
        window.scrollTo(0, 0);
      }}
    >
      {children}
    </a>
  );
}
