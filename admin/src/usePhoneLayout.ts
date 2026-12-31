import { useSyncExternalStore } from "react";

const phoneLayout = "(max-width: 639px)";

function subscribeLayout(update: () => void) {
  const query = window.matchMedia(phoneLayout);
  query.addEventListener("change", update);
  return () => query.removeEventListener("change", update);
}

export function usePhoneLayout() {
  return useSyncExternalStore(subscribeLayout, () => window.matchMedia(phoneLayout).matches);
}
