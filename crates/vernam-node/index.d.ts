// Types for vernam-node (hand-written; keep in step with src/). Every Promise runs on the
// libuv pool; vault and keep callbacks run on the main thread while it waits, so never
// block the main thread on one of these promises. Errors: message starts with
// `PadError::<Variant>` or `TransferError::<Variant>`.

export type Grade = 'PhysicalTrng' | 'TrngXorCsprng' | 'CsprngOnly';
export type Region = 'TextIr' | 'TextRi' | 'BulkIr' | 'BulkRi' | 'ControlIr' | 'ControlRi' | 'Reserve';

export interface KeyVaultCallbacks {
  /** A fresh 32-byte key from a CSPRNG, stored (safeStorage) under `id`. */
  newWrapKey(): { id: string; key: Buffer };
  load(id: string): Buffer | null;
  /** Irreversible; an unknown id is not an error. */
  destroy(id: string): void;
  /** null: no rollback-resistant counter. */
  readCounter(padId: Buffer): number | null;
  /** Never lowers it. */
  advanceCounter(padId: Buffer, value: number): void;
}

export class KeyVault {
  /** The functions are called without `this` and must be synchronous; a throw is a VaultError. */
  constructor(callbacks: KeyVaultCallbacks);
}

export class PadSource {
  static fromBytes(data: Buffer, grade: Grade): PadSource;
  static csprng(len: number): PadSource;
}

export interface PadInfo {
  padId: Buffer;
  padTag: Buffer;
  role: 'I' | 'R';
  entropyGrade: Grade;
  totalLen: number;
  stateVersion: number;
  rollbackDetected: boolean;
  retired: boolean;
  pendingControls: number;
  slabCount: number;
  /** 0 = the primary (phone); a linked device's number otherwise. */
  device: number;
}

export interface Control {
  type: 'Ack' | 'Gift' | 'Epoch' | 'Low' | 'Retire' | 'Split' | 'Revoke' | 'Release' | 'SubEpoch';
  region?: number;
  highestOffset?: number;
  epoch?: number;
  slabIndex?: number;
  newOwner?: string;
  newEpoch?: number;
  newCursor?: number;
  newCounter?: number;
  remaining?: number;
  device?: number;
  a?: number;
  b?: number;
  c0?: number;
  c1?: number;
  finalCursor?: number;
  finalCounter?: number;
  reclaim?: boolean;
  cursors?: number[];
  counters?: number[];
}

export interface Opened {
  kind: 'text' | 'attachment' | 'control';
  text?: string;
  data?: Buffer;
  control?: Control;
  /** Our state was rolled back: send takePendingControls() now. */
  rollbackDetected?: boolean;
  /** Another device of this user's own account sent it. */
  ownParty: boolean;
  /** 0 = that party's primary. */
  senderDevice: number;
}

export interface CarrierAttachment { contentType: string; fileName: string }
export interface SealedFile { envelopeLen: number; entropyGrade: Grade; carrier: CarrierAttachment }
export interface OpenedFile {
  contentType: string;
  fileName: string;
  len: number;
  entropyGrade: Grade;
  ownParty: boolean;
  senderDevice: number;
}

export interface RegionBudget { region: Region; mine: boolean; len: number; remaining: number; messagesLeft: number }
export interface PadBudget {
  regions: RegionBudget[];
  ownedSlabs: number;
  slabBytesRemaining: number;
  textMessagesLeft: number;
  bulkBytesRemaining: number;
}

export interface Assignment {
  region: Region;
  ownParty: boolean;
  device: number;
  ksStart: number;
  ksEnd: number;
  ctrLo: number;
  ctrHi: number;
  revoked: boolean;
  remaining: number;
}
export interface LinkedDevice { device: number; exported: boolean; revoked: boolean }
export interface DeviceInfo { device: number; assignments: Assignment[]; linked: LinkedDevice[] }

export class VernamPad {
  static open(dir: string, vault: KeyVault): Promise<VernamPad>;
  /** Tests and tools; a Desktop gets its pad from its phone (TransferListener). */
  static create(dir: string, padId: Buffer, source: PadSource, myIdentity: Buffer, peerIdentity: Buffer, vault: KeyVault): Promise<VernamPad>;
  info(): Promise<PadInfo>;
  encryptText(text: string): Promise<Buffer>;
  /** `keep` runs before the range is consumed: store, return true; false rejects with PadError::Io. */
  decrypt(envelope: Buffer, fromOwnDevice?: boolean, keep?: (opened: Opened) => boolean): Promise<Opened>;
  encryptFile(inputPath: string, outputPath: string, contentType: string, fileName: string): Promise<SealedFile>;
  decryptFile(inputPath: string, outputPath: string, fromOwnDevice?: boolean, keep?: (file: OpenedFile) => boolean): Promise<OpenedFile>;
  encryptAck(region: Region): Promise<Buffer>;
  encryptAcks(): Promise<Buffer[]>;
  takePendingControls(): Promise<Buffer[]>;
  takeDueControls(): Promise<Buffer[]>;
  controlsPending(): Promise<boolean>;
  recommendAttachmentMode(len: number): Promise<'PadProtected' | 'SignalOnly'>;
  budget(): Promise<PadBudget>;
  deviceInfo(): Promise<DeviceInfo>;
  /** Linked device on unlink: the RELEASE envelope; send it, then shred(). */
  release(): Promise<Buffer>;
  retire(): Promise<Buffer>;
  shred(): Promise<void>;
}

export interface PadSetup { dir: string; myIdentity: Buffer; peerIdentity: Buffer }
export interface TransferOptions {
  connectTimeoutMs?: number;
  ioTimeoutMs?: number;
  acceptTimeoutMs?: number;
  maxPadLen?: number;
}
export interface VerifyCode { words: string[]; digits: string }
export type Progress = (done: number, total: number) => void;

export class PendingPad {
  verify(): VerifyCode;
  totalLen(): number;
  confirm(): VernamPad;
  discard(): Promise<void>;
}

export class ReceiverPairing {
  constructor(hints: string[]);
  static fromBytes(bytes: Buffer): ReceiverPairing;
  qrText(): Promise<string>;
  toBytes(): Promise<Buffer>;
}

export class TransferListener {
  static bind(address: string): TransferListener;
  port(): number;
  cancel(): void;
  receiveDeviceQr(pairing: ReceiverPairing, setup: PadSetup, options: TransferOptions | null | undefined, vault: KeyVault, onProgress?: Progress): Promise<PendingPad>;
  receiveDeviceCode(code: string, setup: PadSetup, options: TransferOptions | null | undefined, vault: KeyVault, onProgress?: Progress): Promise<PendingPad>;
}

export function readDeviceCourier(path: string, pairing: ReceiverPairing, setup: PadSetup, options: TransferOptions | null | undefined, vault: KeyVault, onProgress?: Progress): Promise<PendingPad>;
export function envelopePadTag(envelope: Buffer): Buffer | null;
export function padTagFor(padId: Buffer): Buffer;
export function generatePairingCode(): string;
