<script lang="ts">
  let { size = 32 }: { size?: number } = $props();
  const id = `ss-${Math.random().toString(36).slice(2, 8)}`;
</script>

<svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true">
  <defs>
    <linearGradient id={id} x1="6" y1="4" x2="60" y2="62" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#8b7bff" />
      <stop offset="1" stop-color="#2dd4bf" />
    </linearGradient>
  </defs>
  <rect width="64" height="64" rx="16" fill="url(#{id})" />
  <g
    transform="translate(12 12) scale(1.6667)"
    fill="none"
    stroke="#fff"
    stroke-width="2.3"
    stroke-linecap="round"
    stroke-linejoin="round"
  >
    <path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8" />
    <path d="M21 3v5h-5" />
    <path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16" />
    <path d="M8 16H3v5" />
    <rect x="9.1" y="9.1" width="5.8" height="5.8" rx="1.3" fill="#fff" stroke="none" />
  </g>
</svg>
