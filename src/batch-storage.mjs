export function createBatchStorage(invoke) {
  let revision = 0;
  let pending = Promise.resolve();

  return {
    revision: () => revision,
    latest: () => invoke('load_batch'),
    accept(saved) {
      revision = saved?.revision ?? 0;
      return saved?.batch;
    },
    save(batch) {
      // Capture this transition now, even if an earlier write is still pending.
      const snapshot = structuredClone(batch);
      const write = pending.then(async () => {
        revision = await invoke('save_batch', { revision, batch: snapshot });
      });
      pending = write.catch(() => {});
      return write;
    }
  };
}
