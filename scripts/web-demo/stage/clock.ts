/**
 * The time of the play. It stands still while nobody can see the stage, and it
 * asks for frames only while something waits for it.
 */
export class Clock {
  private now = 0;
  private last = 0;
  private frame = 0;
  private seen = true;
  private readonly jobs = new Set<(now: number) => boolean>();
  ended = false;

  private readonly tick = (at: number) => {
    // A long pause of the page is no jump of the play.
    this.now += Math.min(64, at - this.last);
    this.last = at;
    for (const job of this.jobs) if (job(this.now)) this.jobs.delete(job);
    this.frame = 0;
    this.wake();
  };

  private wake(): void {
    if (this.frame || !this.seen || this.jobs.size === 0) return;
    if (this.last === 0 || performance.now() - this.last > 64)
      this.last = performance.now();
    this.frame = requestAnimationFrame(this.tick);
  }

  see(seen: boolean): void {
    this.seen = seen;
    if (seen) this.wake();
    else {
      cancelAnimationFrame(this.frame);
      this.frame = 0;
      this.last = 0;
    }
  }

  /** Runs `draw` with 0 to 1 for `ms`. */
  tween(ms: number, draw: (part: number) => void): Promise<void> {
    if (this.ended) return Promise.resolve();
    const from = this.now;
    return new Promise((resolve) => {
      this.jobs.add((now) => {
        const part = this.ended ? 1 : Math.min(1, (now - from) / ms);
        draw(part);
        if (part === 1) resolve();
        return part === 1;
      });
      this.wake();
    });
  }

  wait(ms: number): Promise<void> {
    return this.tween(ms, () => {});
  }

  /** Lets everything that waits finish at once. */
  end(): void {
    this.ended = true;
    for (const job of this.jobs) job(this.now);
    this.jobs.clear();
    cancelAnimationFrame(this.frame);
    this.frame = 0;
  }
}
