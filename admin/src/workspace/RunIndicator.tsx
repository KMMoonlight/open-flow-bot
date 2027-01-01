export function RunIndicator({ size = 16, label }: { size?: number; label?: string }) {
  return <svg className="ws-run-indicator" width={size} height={size} viewBox="0 0 24 24" fill="currentColor"
    aria-hidden={label ? undefined : true} role={label ? "img" : undefined} aria-label={label}>
    {[0, 45].map(offset => <g key={offset}>
      {[0, 90, 180, 270].map(angle => <path key={angle} transform={`rotate(${angle + offset} 12 12)`}
        d="M12 9.5C10.9 9.5 10 5.9 10 3.5a2 2 0 0 1 4 0C14 5.9 13.1 9.5 12 9.5Z" />)}
    </g>)}
  </svg>;
}
