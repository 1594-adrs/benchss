const STORAGE = "muted";

let context: AudioContext | null = null;
let muted = localStorage.getItem(STORAGE) === "yes";

export const isMuted = () => muted;

export function mute(on: boolean) {
  muted = on;
  localStorage.setItem(STORAGE, on ? "yes" : "no");
}

/** The sound of wood on wood; lower and longer when a piece is taken. */
export function knock(capture: boolean) {
  if (muted) return;
  context ??= new AudioContext();
  const length = capture ? 0.13 : 0.07;
  const buffer = context.createBuffer(1, context.sampleRate * length, context.sampleRate);
  const samples = buffer.getChannelData(0);
  for (let i = 0; i < samples.length; i++) samples[i] = (Math.random() * 2 - 1) * (1 - i / samples.length) ** 6;
  const source = new AudioBufferSourceNode(context, { buffer });
  const filter = new BiquadFilterNode(context, { type: "bandpass", frequency: capture ? 620 : 1050, Q: 1.4 });
  const volume = new GainNode(context, { gain: capture ? 0.9 : 0.6 });
  source.connect(filter).connect(volume).connect(context.destination);
  source.start();
}
