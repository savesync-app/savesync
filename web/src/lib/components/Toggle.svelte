<script lang="ts">
  interface Props {
    checked: boolean;
    label?: string;
    description?: string;
    disabled?: boolean;
    onchange: (v: boolean) => void;
  }
  let { checked, label, description, disabled = false, onchange }: Props = $props();
</script>

<label class="toggle" class:disabled>
  <span class="text">
    {#if label}<span class="label">{label}</span>{/if}
    {#if description}<span class="desc">{description}</span>{/if}
  </span>
  <input type="checkbox" role="switch" {checked} {disabled} onchange={(e) => onchange(e.currentTarget.checked)} />
  <span class="track" aria-hidden="true"><span class="thumb"></span></span>
</label>

<style>
  .toggle {
    display: flex;
    align-items: center;
    gap: 16px;
    cursor: pointer;
    position: relative;
  }
  .disabled {
    opacity: 0.5;
    cursor: default;
  }
  .text {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .label {
    font-weight: 560;
  }
  .desc {
    color: var(--text-3);
    font-size: 12.5px;
  }
  input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
  .track {
    flex: none;
    width: 40px;
    height: 23px;
    border-radius: 99px;
    background: var(--surface-3);
    border: 1px solid var(--border-strong);
    position: relative;
    transition: background 0.18s;
  }
  .thumb {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 17px;
    height: 17px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.35);
    transition: transform 0.18s;
  }
  input:checked + .track {
    background: var(--accent);
    border-color: transparent;
  }
  input:checked + .track .thumb {
    transform: translateX(17px);
  }
  input:focus-visible + .track {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
