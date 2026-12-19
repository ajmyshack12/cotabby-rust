// A one-shot local speech worker. Only the final UTF-8 transcript goes to stdout.
import { fileURLToPath } from 'node:url';
import { Buffer } from 'node:buffer';

const sampleRate = 16000;
const maxBytes = 120 * sampleRate * 2;

async function readAudio(stream) {
  const chunks = [];
  let size = 0;
  for await (const chunk of stream) {
    size += chunk.length;
    if (size > maxBytes) throw new Error('The recording exceeds two minutes.');
    chunks.push(chunk);
  }
  if (!size || size % 2) throw new Error('Invalid PCM16 recording.');
  const pcm = Buffer.concat(chunks);
  const samples = new Float32Array(size / 2);
  for (let i = 0; i < samples.length; i++) samples[i] = pcm.readInt16LE(i * 2) / 32768;
  return samples;
}

async function main() {
  const samples = await readAudio(process.stdin);
  if (samples.every(value => value === 0)) return;
  globalThis.fetch = () => { throw new Error('Network access is disabled during dictation.'); };
  console.log = console.error;
  const { env, pipeline } = await import('@huggingface/transformers');
  env.allowRemoteModels = false;
  env.allowLocalModels = true;
  env.useFSCache = false;
  env.localModelPath = fileURLToPath(new URL('./models/', import.meta.url));
  // The Windows x64 runtime uses CPU inference and local quantized weights.
  const recognize = await pipeline('automatic-speech-recognition', 'whisper-base', {
    dtype: 'q8', device: 'cpu', local_files_only: true,
    session_options: { intraOpNumThreads: 3, interOpNumThreads: 1 },
  });
  try {
    const result = await recognize(samples, {
      language: 'english', task: 'transcribe', chunk_length_s: 30,
      stride_length_s: 5, return_timestamps: true,
    });
    process.stdout.write(result.text.trim());
  } finally {
    samples.fill(0);
    await recognize.dispose();
  }
}

main().catch(() => {
  // A dependency error may contain speech fragments.
  process.exitCode = 1;
});
