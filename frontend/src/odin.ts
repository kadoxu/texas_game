import { Actor, HttpAgent } from "@dfinity/agent";
import { Delegation, DelegationChain, DelegationIdentity, Ed25519KeyIdentity } from "@dfinity/identity";

const SIWB_CANISTER_ID = "bcxqa-kqaaa-aaaak-qotba-cai";
const DEFAULT_IC_HOST = "https://ic0.app";
const ODIN_API_URL = "https://api.odin.fun/v1";

type SiwbResponse<T> = { Ok: T } | { Err: string };

type SignedDelegation = {
  signature: Uint8Array | number[];
  delegation: {
    pubkey: Uint8Array | number[];
    targets: [] | [unknown[]];
    expiration: bigint;
  };
};

type OkxBitcoinProvider = {
  connect?: () => Promise<{ address: string; publicKey: string }>;
  requestAccounts?: () => Promise<string[]>;
  getAccounts?: () => Promise<string[]>;
  getPublicKey: () => Promise<string>;
  signMessage: (message: string, type?: "ecdsa" | "bip322-simple") => Promise<string>;
};

type OdinLoginResult = {
  address: string;
  publicKey: string;
  principal: string;
  token: string;
  delegation: unknown;
};

declare global {
  interface Window {
    okxwallet?: {
      bitcoin?: OkxBitcoinProvider;
    };
  }
}

export async function connectOdinWithOkx(): Promise<OdinLoginResult> {
  const wallet = window.okxwallet?.bitcoin;
  if (!wallet) {
    throw new Error("未检测到 OKX Wallet 比特币插件，请确认已安装并刷新页面");
  }

  const connected = wallet.connect
    ? await wallet.connect()
    : {
        address: (await (wallet.requestAccounts?.() ?? wallet.getAccounts?.() ?? Promise.resolve([])))[0] ?? "",
        publicKey: await wallet.getPublicKey()
      };
  const address = connected.address;
  if (!address) {
    throw new Error("OKX Wallet 没有返回可用比特币地址");
  }

  const publicKey = connected.publicKey || await wallet.getPublicKey();
  const actor = createSiwbActor();
  const prepareResponse = await actor.siwb_prepare_login(address) as SiwbResponse<string>;
  if ("Err" in prepareResponse) {
    throw new Error(`Odin 登录准备失败：${prepareResponse.Err}`);
  }

  const signature = await wallet.signMessage(prepareResponse.Ok, "bip322-simple");
  const identity = await completeSiwbLogin({
    actor,
    address,
    publicKey,
    signature
  });
  const token = await authenticateWithOdin(identity);

  return {
    address,
    publicKey,
    principal: identity.getPrincipal().toString(),
    token,
    delegation: identity.getDelegation().toJSON()
  };
}

function createSiwbActor() {
  const agent = new HttpAgent({ host: DEFAULT_IC_HOST });
  return Actor.createActor(idlFactory, {
    agent,
    canisterId: SIWB_CANISTER_ID
  }) as Record<string, (...args: unknown[]) => Promise<unknown>>;
}

async function completeSiwbLogin({
  actor,
  address,
  publicKey,
  signature
}: {
  actor: Record<string, (...args: unknown[]) => Promise<unknown>>;
  address: string;
  publicKey: string;
  signature: string;
}) {
  const sessionIdentity = Ed25519KeyIdentity.generate();
  const sessionPublicKey = new Uint8Array(sessionIdentity.getPublicKey().toDer());
  const loginResponse = await actor.siwb_login(
    signature,
    address,
    publicKey,
    sessionPublicKey,
    { Bip322Simple: null }
  ) as SiwbResponse<{ user_canister_pubkey: Uint8Array | number[]; expiration: bigint }>;

  if ("Err" in loginResponse) {
    throw new Error(`Odin 登录验证失败：${loginResponse.Err}`);
  }

  const delegationResponse = await actor.siwb_get_delegation(
    address,
    sessionPublicKey,
    loginResponse.Ok.expiration
  ) as SiwbResponse<SignedDelegation>;

  if ("Err" in delegationResponse) {
    throw new Error(`Odin 授权委托失败：${delegationResponse.Err}`);
  }

  const delegation = delegationResponse.Ok;
  const chain = DelegationChain.fromDelegations(
    [
      {
        delegation: new Delegation(
          toUint8Array(delegation.delegation.pubkey).buffer as any,
          delegation.delegation.expiration,
          delegation.delegation.targets[0] as any
        ),
        signature: asSignature(toUint8Array(delegation.signature)) as any
      }
    ],
    asDerEncodedPublicKey(toUint8Array(loginResponse.Ok.user_canister_pubkey)) as any
  );

  return DelegationIdentity.fromDelegation(sessionIdentity, chain);
}

async function authenticateWithOdin(identity: DelegationIdentity) {
  const timestamp = Date.now().toString();
  const signature = await identity.sign(new TextEncoder().encode(timestamp));
  const response = await fetch(`${ODIN_API_URL}/auth`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json"
    },
    body: JSON.stringify({
      timestamp,
      signature: bytesToBase64(new Uint8Array(signature)),
      delegation: JSON.stringify(identity.getDelegation().toJSON())
    })
  });

  if (!response.ok) {
    const detail = await response.text().catch(() => response.statusText);
    throw new Error(`Odin API 授权失败：${detail}`);
  }

  const data = await response.json() as { token?: string };
  if (!data.token) {
    throw new Error("Odin API 未返回访问令牌");
  }
  return data.token;
}

function toUint8Array(value: Uint8Array | number[]) {
  return value instanceof Uint8Array ? value : new Uint8Array(value);
}

function asSignature(value: Uint8Array) {
  const buffer = value.buffer as ArrayBuffer & { __signature__?: void };
  buffer.__signature__ = undefined;
  return buffer as ArrayBuffer & { __signature__: void };
}

function asDerEncodedPublicKey(value: Uint8Array) {
  const buffer = value.buffer as ArrayBuffer & { __derEncodedPublicKey__?: void };
  buffer.__derEncodedPublicKey__ = undefined;
  return buffer as ArrayBuffer & { __derEncodedPublicKey__: void };
}

function bytesToBase64(bytes: Uint8Array) {
  let binary = "";
  bytes.forEach((byte) => {
    binary += String.fromCharCode(byte);
  });
  return btoa(binary);
}
const idlFactory = ({ IDL }: { IDL: any }) => {
  const Principal = IDL.Vec(IDL.Nat8);
  const Address = IDL.Text;
  const PublicKey = IDL.Vec(IDL.Nat8);
  const SessionKey = PublicKey;
  const Timestamp = IDL.Nat64;
  const DelegationRecord = IDL.Record({
    pubkey: PublicKey,
    targets: IDL.Opt(IDL.Vec(IDL.Principal)),
    expiration: Timestamp
  });
  const SignedDelegationRecord = IDL.Record({
    signature: IDL.Vec(IDL.Nat8),
    delegation: DelegationRecord
  });
  const GetDelegationResponse = IDL.Variant({
    Ok: SignedDelegationRecord,
    Err: IDL.Text
  });
  const LoginDetails = IDL.Record({
    user_canister_pubkey: PublicKey,
    expiration: Timestamp
  });
  const LoginResponse = IDL.Variant({ Ok: LoginDetails, Err: IDL.Text });
  const PrepareLoginResponse = IDL.Variant({ Ok: IDL.Text, Err: IDL.Text });
  const SignMessageType = IDL.Variant({
    Bip322Simple: IDL.Null,
    ECDSA: IDL.Null
  });

  return IDL.Service({
    get_principal: IDL.Func([Address], [IDL.Variant({ Ok: Principal, Err: IDL.Text })], ["query"]),
    siwb_get_delegation: IDL.Func([Address, SessionKey, Timestamp], [GetDelegationResponse], ["query"]),
    siwb_login: IDL.Func([IDL.Text, Address, IDL.Text, SessionKey, SignMessageType], [LoginResponse], []),
    siwb_prepare_login: IDL.Func([Address], [PrepareLoginResponse], [])
  });
};
