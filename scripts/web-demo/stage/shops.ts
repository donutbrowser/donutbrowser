/**
 * The three shops of the play. Each has its own language, look and pace. The
 * names, the hosts and the people are invented.
 */
export interface Message {
  from: string;
  about: string;
  asks: string;
  answer: string;
}
export interface Shop {
  key: "tidewear" | "nordlicht" | "osaka";
  name: string;
  host: string;
  lang: string;
  inbox: string;
  title: string;
  placeholder: string;
  send: string;
  sent: string;
  messages: Message[];
  /** Letters in a second, the milliseconds of one way of the pointer, and how far the way bends. */
  types: number;
  moves: number;
  bends: number;
  /** Milliseconds before the first move. */
  after: number;
}

export const SHOPS: Shop[] = [
  {
    key: "tidewear",
    name: "Tidewear",
    host: "seller.tidewear.example/messages",
    lang: "en",
    inbox: "Messages",
    title: "Messages · Tidewear",
    placeholder: "Write a reply",
    send: "Send",
    sent: "Sent",
    types: 92,
    moves: 215,
    bends: 0.16,
    after: 90,
    messages: [
      {
        from: "Maya R.",
        about: "Rain jacket, navy",
        asks: "Does the navy rain jacket run small?",
        answer: "It is true to size. Between two sizes, take the larger one.",
      },
      {
        from: "Owen P.",
        about: "Order 8229",
        asks: "Can I still change my address?",
        answer: "Yes, your order ships tomorrow. Send me the new one.",
      },
      {
        from: "Lena K.",
        about: "Wool beanie",
        asks: "Is the wool beanie back in stock?",
        answer: "Yes, grey and navy came in this morning.",
      },
    ],
  },
  {
    key: "nordlicht",
    name: "Nordlicht Home",
    host: "admin.nordlicht.example/nachrichten",
    lang: "de",
    inbox: "Nachrichten",
    title: "Nachrichten · Nordlicht",
    placeholder: "Antwort schreiben",
    send: "Senden",
    sent: "Gesendet",
    types: 62,
    moves: 300,
    bends: -0.22,
    after: 260,
    messages: [
      {
        from: "Jonas W.",
        about: "Tischlampe Fjord",
        asks: "Ist die Tischlampe Fjord dimmbar?",
        answer:
          "Ja, mit jedem LED-Dimmer. Das passende Leuchtmittel liegt bei.",
      },
      {
        from: "Ida Albers",
        about: "Bestellung 2207",
        asks: "Wann kommt mein Regal an?",
        answer:
          "Am Dienstag zwischen 10 und 14 Uhr. Die Spedition ruft vorher an.",
      },
    ],
  },
  {
    key: "osaka",
    name: "Osaka Craft",
    host: "manage.osakacraft.example/inbox",
    lang: "ja",
    inbox: "受信箱",
    title: "受信箱 · Osaka Craft",
    placeholder: "返信を書く",
    send: "送信",
    sent: "送信済み",
    types: 25,
    moves: 350,
    bends: 0.3,
    after: 430,
    messages: [
      {
        from: "森 由美",
        about: "湯のみ、藍色",
        asks: "この湯のみは電子レンジで使えますか？",
        answer: "はい、お使いいただけます。食洗機は避けてください。",
      },
      {
        from: "田中 健",
        about: "ギフト包装",
        asks: "ギフト包装はできますか？",
        answer: "はい、無料で承ります。のし紙もお付けできます。",
      },
    ],
  },
];
