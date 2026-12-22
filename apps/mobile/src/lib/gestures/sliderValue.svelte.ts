// The value a slider shows (decision record 0147): the one under the finger,
// then the one it sent until the project has it. Without that, the slider went
// back to the project's old value until the edit was answered, and a quick
// correction back to that old value looked like no change, and was lost.

/** What a slider's value acts on. */
export interface SliderValueHost {
  /** The project's own value. */
  readonly value: number;
  /** Shows what sending `value` would do, while the finger is on it. */
  tryOut(value: number): void;
  /** Shows the project as it is again. */
  dropTrial(): void;
  /** Changes the project's value. */
  send(value: number): void;
  /** Resolves when the edits asked so far are answered. */
  editsAnswered(): Promise<unknown>;
  /** Hears each value under the finger, then `null` once it is over: put back, or its edit answered. */
  moved(value: number | null): void;
}

export class SliderValue {
  /** Under the finger, not sent yet. */
  private moving = $state<number | null>(null);
  /** Sent, or waiting to be, and not the project's yet. */
  private sent = $state<number | null>(null);
  /** Counts the values sent: only the last one's answer is waited for. */
  private sendings = 0;

  constructor(private readonly host: SliderValueHost) {}

  get shown(): number {
    return this.moving ?? this.left;
  }

  get isMoving(): boolean {
    return this.moving !== null;
  }

  /** What the slider was left on. */
  private get left(): number {
    return this.sent ?? this.host.value;
  }

  /** The finger, or a key, is on `value`. */
  slide(value: number): void {
    if (value !== this.shown) {
      this.moving = value;
      this.host.moved(value);
      this.host.tryOut(value);
    }
  }

  /** The finger left `value`: it is sent, once, when it changes something. */
  async finish(value: number): Promise<void> {
    if (this.moving === null) {
      return;
    }
    if (value === this.left) {
      this.putBack();
      return;
    }
    this.moving = null;
    await this.send(value);
  }

  /** The finger is taken away, or left where it started: nothing is sent. */
  putBack(): void {
    this.moving = null;
    this.host.moved(null);
    this.host.dropTrial();
  }

  /** The slider goes away: a value still under the finger is never sent. */
  forget(): void {
    this.sendings += 1;
    if (this.moving !== null) {
      this.putBack();
    } else if (this.sent !== null) {
      this.host.moved(null);
    }
  }

  /** Sends `value`, once the one sent before it is the project's: the tools change what the project says. */
  private async send(value: number): Promise<void> {
    this.sendings += 1;
    const sending = this.sendings;
    const isAnotherOnItsWay = this.sent !== null;
    this.sent = value;
    if (isAnotherOnItsWay) {
      await this.host.editsAnswered();
    }
    if (sending !== this.sendings) {
      return;
    }
    this.host.send(value);
    // What no edit changes (the playhead) is there at once.
    if (this.host.value !== value) {
      await this.host.editsAnswered();
    }
    if (sending === this.sendings) {
      this.sent = null;
      if (this.moving === null) {
        this.host.moved(null);
      }
    }
  }
}
