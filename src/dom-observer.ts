// Shared single MutationObserver dispatcher for page-world inject modules.
// Keeps DOM observation to one observer instance per page instead of
// spawning separate full-subtree observers across inject, adblock, and HUD.

type MutationSubscriber = (mutations: MutationRecord[]) => void;

const subscribers = new Set<MutationSubscriber>();
let sharedObserver: MutationObserver | null = null;
let unloadBound = false;

export function hasElementNodes(nodes: NodeList): boolean {
  for (let i = 0; i < nodes.length; i++) {
    if (nodes[i] instanceof Element) return true;
  }
  return false;
}

function dispatchMutations(mutations: MutationRecord[]): void {
  for (const subscriber of subscribers) {
    try {
      subscriber(mutations);
    } catch {
      // Never let one subscriber break others on the shared observer.
    }
  }
}

function disconnectSharedObserver(): void {
  sharedObserver?.disconnect();
  sharedObserver = null;
}

function ensureSharedObserver(): void {
  if (sharedObserver || typeof MutationObserver !== "function") return;
  const root = document.documentElement || document;
  if (!root) return;
  sharedObserver = new MutationObserver(dispatchMutations);
  sharedObserver.observe(root, { childList: true, subtree: true });

  if (!unloadBound) {
    unloadBound = true;
    window.addEventListener(
      "beforeunload",
      () => {
        disconnectSharedObserver();
        subscribers.clear();
      },
      { once: true }
    );
  }
}

export function subscribeElementMutations(subscriber: MutationSubscriber): () => void {
  subscribers.add(subscriber);
  ensureSharedObserver();
  return () => {
    subscribers.delete(subscriber);
    if (subscribers.size === 0) {
      disconnectSharedObserver();
    }
  };
}
