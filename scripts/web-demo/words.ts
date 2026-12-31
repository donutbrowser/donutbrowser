/** The words of the web demo that the app itself does not have. */
interface Words {
  groups: Record<
    "shops" | "ads" | "social" | "research" | "team" | "private",
    string
  >;
  profiles: Record<
    | "support"
    | "prices"
    | "market"
    | "suppliers"
    | "reviews"
    | "travel"
    | "banking"
    | "forum"
    | "newsletter"
    | "checkout",
    string
  >;
  agent: {
    openSeller: string;
    today: string;
    openOrders: string;
    count: string;
    noOrders: string;
    late: string;
    readOrder: string;
    openAccount: string;
    readWarning: string;
    warning: string;
    none: string;
    openPage: string;
    readPage: string;
    sample: string;
    stopped: string;
  };
  /** The task of the play, and what the agent says about its work. */
  messages: {
    task: string;
    column: string;
    /** The app's own sentence about the result, for a phone, where no app runs. */
    result: string;
    done: string;
    opens: string;
    answers: string;
    sent: string;
  };
  sitesSee: string;
  /** The button that plays the demo once more. */
  replay: string;
  unavailable: string;
  signIn: string;
}

const en: Words = {
  groups: {
    shops: "Shops",
    ads: "Ads",
    social: "Social",
    research: "Research",
    team: "Team",
    private: "Private",
  },
  profiles: {
    support: "Support desk",
    prices: "Price watch",
    market: "Market research",
    suppliers: "Suppliers",
    reviews: "Reviews Japan",
    travel: "Travel",
    banking: "Banking",
    forum: "Forum",
    newsletter: "Newsletter",
    checkout: "Test checkout",
  },
  agent: {
    openSeller: "Opens the seller page",
    today: "Looks at today's numbers",
    openOrders: "Opens the orders",
    count: "Counts the new orders: {n}",
    noOrders: "No new orders since yesterday",
    late: "Order {id} is late",
    readOrder: "Reads order {id}",
    openAccount: "Opens the account page",
    readWarning: "Reads the account warning",
    warning: "Account warning",
    none: "None",
    openPage: "Opens the page",
    readPage: "Reads the page",
    sample: "Sample answer. In the app, the agent works in your own profiles.",
    stopped: "Stopped",
  },
  messages: {
    task: "Answer the new messages",
    column: "Messages answered",
    result: "7 messages answered in 3 profiles",
    done: "Answered: {names}",
    opens: "Opens the messages",
    answers: "Answers {name}",
    sent: "Answer sent to {name}",
  },
  sitesSee: "What websites see",
  replay: "Play again",
  unavailable: "This works in the app, not in the demo.",
  signIn: "Signed in",
};

const es: Words = {
  groups: {
    shops: "Tiendas",
    ads: "Anuncios",
    social: "Redes",
    research: "Investigación",
    team: "Equipo",
    private: "Privado",
  },
  profiles: {
    support: "Atención al cliente",
    prices: "Control de precios",
    market: "Estudio de mercado",
    suppliers: "Proveedores",
    reviews: "Reseñas Japón",
    travel: "Viajes",
    banking: "Banco",
    forum: "Foro",
    newsletter: "Boletín",
    checkout: "Prueba de pago",
  },
  agent: {
    openSeller: "Abre la página del vendedor",
    today: "Mira los datos de hoy",
    openOrders: "Abre los pedidos",
    count: "Cuenta los pedidos nuevos: {n}",
    noOrders: "Ningún pedido nuevo desde ayer",
    late: "El pedido {id} va con retraso",
    readOrder: "Lee el pedido {id}",
    openAccount: "Abre la página de la cuenta",
    readWarning: "Lee el aviso de la cuenta",
    warning: "Aviso en la cuenta",
    none: "Ninguno",
    openPage: "Abre la página",
    readPage: "Lee la página",
    sample:
      "Respuesta de ejemplo. En la aplicación, el agente trabaja en tus propios perfiles.",
    stopped: "Detenido",
  },
  messages: {
    task: "Responde a los mensajes nuevos",
    column: "Mensajes respondidos",
    result: "7 mensajes respondidos en 3 perfiles",
    done: "Respondidos: {names}",
    opens: "Abre los mensajes",
    answers: "Responde a {name}",
    sent: "Respuesta enviada a {name}",
  },
  sitesSee: "Lo que ven los sitios web",
  replay: "Reproducir otra vez",
  unavailable: "Esto funciona en la aplicación, no en la demo.",
  signIn: "Sesión iniciada",
};

const fr: Words = {
  groups: {
    shops: "Boutiques",
    ads: "Publicité",
    social: "Réseaux",
    research: "Recherche",
    team: "Équipe",
    private: "Privé",
  },
  profiles: {
    support: "Service client",
    prices: "Suivi des prix",
    market: "Étude de marché",
    suppliers: "Fournisseurs",
    reviews: "Avis Japon",
    travel: "Voyages",
    banking: "Banque",
    forum: "Forum",
    newsletter: "Newsletter",
    checkout: "Test de paiement",
  },
  agent: {
    openSeller: "Ouvre la page du vendeur",
    today: "Regarde les chiffres du jour",
    openOrders: "Ouvre les commandes",
    count: "Compte les nouvelles commandes : {n}",
    noOrders: "Aucune nouvelle commande depuis hier",
    late: "La commande {id} est en retard",
    readOrder: "Lit la commande {id}",
    openAccount: "Ouvre la page du compte",
    readWarning: "Lit l’avertissement du compte",
    warning: "Avertissement sur le compte",
    none: "Aucun",
    openPage: "Ouvre la page",
    readPage: "Lit la page",
    sample:
      "Réponse d’exemple. Dans l’application, l’agent travaille dans vos propres profils.",
    stopped: "Arrêté",
  },
  messages: {
    task: "Réponds aux nouveaux messages",
    column: "Messages traités",
    result: "7 messages traités dans 3 profils",
    done: "Réponses envoyées à {names}",
    opens: "Ouvre les messages",
    answers: "Répond à {name}",
    sent: "Réponse envoyée à {name}",
  },
  sitesSee: "Ce que voient les sites web",
  replay: "Rejouer",
  unavailable: "Cela fonctionne dans l’application, pas dans la démo.",
  signIn: "Connecté",
};

const ja: Words = {
  groups: {
    shops: "ショップ",
    ads: "広告",
    social: "SNS",
    research: "調査",
    team: "チーム",
    private: "個人",
  },
  profiles: {
    support: "サポート窓口",
    prices: "価格チェック",
    market: "市場調査",
    suppliers: "仕入先",
    reviews: "日本のレビュー",
    travel: "旅行",
    banking: "銀行",
    forum: "フォーラム",
    newsletter: "ニュースレター",
    checkout: "決済テスト",
  },
  agent: {
    openSeller: "販売者ページを開きます",
    today: "今日の数字を確認します",
    openOrders: "注文を開きます",
    count: "新しい注文を数えます: {n}",
    noOrders: "昨日から新しい注文はありません",
    late: "注文 {id} が遅れています",
    readOrder: "注文 {id} を読みます",
    openAccount: "アカウントページを開きます",
    readWarning: "アカウントの警告を読みます",
    warning: "アカウントの警告",
    none: "なし",
    openPage: "ページを開きます",
    readPage: "ページを読みます",
    sample:
      "サンプルの回答です。アプリでは、エージェントがあなたのプロファイルで作業します。",
    stopped: "停止しました",
  },
  messages: {
    task: "新しいメッセージに返信して",
    column: "返信したメッセージ",
    result: "3件のプロファイルで7件のメッセージに返信しました",
    done: "返信済み：{names}",
    opens: "メッセージを開きます",
    answers: "{name}さんに返信しています",
    sent: "{name}さんに送信しました",
  },
  sitesSee: "サイトから見える情報",
  replay: "もう一度再生",
  unavailable: "この操作はデモではなくアプリで使えます。",
  signIn: "ログイン中",
};

const ko: Words = {
  groups: {
    shops: "쇼핑몰",
    ads: "광고",
    social: "소셜",
    research: "조사",
    team: "팀",
    private: "개인",
  },
  profiles: {
    support: "고객 지원",
    prices: "가격 확인",
    market: "시장 조사",
    suppliers: "공급업체",
    reviews: "일본 리뷰",
    travel: "여행",
    banking: "은행",
    forum: "포럼",
    newsletter: "뉴스레터",
    checkout: "결제 테스트",
  },
  agent: {
    openSeller: "판매자 페이지를 엽니다",
    today: "오늘 수치를 봅니다",
    openOrders: "주문을 엽니다",
    count: "새 주문을 셉니다: {n}",
    noOrders: "어제부터 새 주문이 없습니다",
    late: "주문 {id} 지연됨",
    readOrder: "주문 {id}을(를) 읽습니다",
    openAccount: "계정 페이지를 엽니다",
    readWarning: "계정 경고를 읽습니다",
    warning: "계정 경고",
    none: "없음",
    openPage: "페이지를 엽니다",
    readPage: "페이지를 읽습니다",
    sample: "예시 답변입니다. 앱에서는 에이전트가 내 프로필에서 작업합니다.",
    stopped: "중지됨",
  },
  messages: {
    task: "새 메시지에 답장해 줘",
    column: "답장한 메시지",
    result: "프로필 3개에서 메시지 7개에 답장했습니다",
    done: "답장 완료: {names}",
    opens: "메시지를 엽니다",
    answers: "{name} 님에게 답장 중",
    sent: "{name} 님에게 보냈습니다",
  },
  sitesSee: "웹사이트가 보는 정보",
  replay: "다시 재생",
  unavailable: "이 기능은 데모가 아니라 앱에서 작동합니다.",
  signIn: "로그인됨",
};

const pt: Words = {
  groups: {
    shops: "Lojas",
    ads: "Anúncios",
    social: "Redes",
    research: "Pesquisa",
    team: "Equipe",
    private: "Privado",
  },
  profiles: {
    support: "Atendimento",
    prices: "Monitor de preços",
    market: "Pesquisa de mercado",
    suppliers: "Fornecedores",
    reviews: "Avaliações Japão",
    travel: "Viagens",
    banking: "Banco",
    forum: "Fórum",
    newsletter: "Newsletter",
    checkout: "Teste de pagamento",
  },
  agent: {
    openSeller: "Abre a página do vendedor",
    today: "Olha os números de hoje",
    openOrders: "Abre os pedidos",
    count: "Conta os pedidos novos: {n}",
    noOrders: "Nenhum pedido novo desde ontem",
    late: "O pedido {id} está atrasado",
    readOrder: "Lê o pedido {id}",
    openAccount: "Abre a página da conta",
    readWarning: "Lê o aviso da conta",
    warning: "Aviso na conta",
    none: "Nenhum",
    openPage: "Abre a página",
    readPage: "Lê a página",
    sample:
      "Resposta de exemplo. No aplicativo, o agente trabalha nos seus próprios perfis.",
    stopped: "Parado",
  },
  messages: {
    task: "Responda às mensagens novas",
    column: "Mensagens respondidas",
    result: "7 mensagens respondidas em 3 perfis",
    done: "Respondidas: {names}",
    opens: "Abre as mensagens",
    answers: "Responde a {name}",
    sent: "Resposta enviada a {name}",
  },
  sitesSee: "O que os sites veem",
  replay: "Reproduzir de novo",
  unavailable: "Isso funciona no aplicativo, não na demonstração.",
  signIn: "Conectado",
};

const ru: Words = {
  groups: {
    shops: "Магазины",
    ads: "Реклама",
    social: "Соцсети",
    research: "Исследования",
    team: "Команда",
    private: "Личное",
  },
  profiles: {
    support: "Поддержка",
    prices: "Цены",
    market: "Анализ рынка",
    suppliers: "Поставщики",
    reviews: "Отзывы Япония",
    travel: "Поездки",
    banking: "Банк",
    forum: "Форум",
    newsletter: "Рассылка",
    checkout: "Тест оплаты",
  },
  agent: {
    openSeller: "Открывает страницу продавца",
    today: "Смотрит цифры за сегодня",
    openOrders: "Открывает заказы",
    count: "Считает новые заказы: {n}",
    noOrders: "Со вчерашнего дня новых заказов нет",
    late: "Заказ {id} задерживается",
    readOrder: "Читает заказ {id}",
    openAccount: "Открывает страницу аккаунта",
    readWarning: "Читает предупреждение аккаунта",
    warning: "Предупреждение аккаунта",
    none: "Нет",
    openPage: "Открывает страницу",
    readPage: "Читает страницу",
    sample:
      "Пример ответа. В приложении агент работает в ваших собственных профилях.",
    stopped: "Остановлено",
  },
  messages: {
    task: "Ответь на новые сообщения",
    column: "Отвеченных сообщений",
    result: "7 отвеченных сообщений в 3 профилях",
    done: "Ответы отправлены: {names}",
    opens: "Открывает сообщения",
    answers: "Отвечает: {name}",
    sent: "Ответ отправлен: {name}",
  },
  sitesSee: "Что видят сайты",
  replay: "Показать ещё раз",
  unavailable: "Это работает в приложении, а не в демо.",
  signIn: "Вход выполнен",
};

const vi: Words = {
  groups: {
    shops: "Cửa hàng",
    ads: "Quảng cáo",
    social: "Mạng xã hội",
    research: "Nghiên cứu",
    team: "Nhóm",
    private: "Riêng tư",
  },
  profiles: {
    support: "Hỗ trợ khách hàng",
    prices: "Theo dõi giá",
    market: "Nghiên cứu thị trường",
    suppliers: "Nhà cung cấp",
    reviews: "Đánh giá Nhật Bản",
    travel: "Du lịch",
    banking: "Ngân hàng",
    forum: "Diễn đàn",
    newsletter: "Bản tin",
    checkout: "Thử thanh toán",
  },
  agent: {
    openSeller: "Mở trang người bán",
    today: "Xem số liệu hôm nay",
    openOrders: "Mở danh sách đơn hàng",
    count: "Đếm đơn hàng mới: {n}",
    noOrders: "Không có đơn mới từ hôm qua",
    late: "Đơn {id} bị trễ",
    readOrder: "Đọc đơn {id}",
    openAccount: "Mở trang tài khoản",
    readWarning: "Đọc cảnh báo của tài khoản",
    warning: "Cảnh báo tài khoản",
    none: "Không có",
    openPage: "Mở trang",
    readPage: "Đọc trang",
    sample:
      "Câu trả lời mẫu. Trong ứng dụng, tác nhân làm việc trong hồ sơ của bạn.",
    stopped: "Đã dừng",
  },
  messages: {
    task: "Trả lời các tin nhắn mới",
    column: "Tin nhắn đã trả lời",
    result: "7 tin nhắn đã trả lời trong 3 hồ sơ",
    done: "Đã trả lời: {names}",
    opens: "Mở tin nhắn",
    answers: "Trả lời {name}",
    sent: "Đã gửi câu trả lời cho {name}",
  },
  sitesSee: "Những gì trang web thấy",
  replay: "Phát lại",
  unavailable: "Tính năng này có trong ứng dụng, không có trong bản demo.",
  signIn: "Đã đăng nhập",
};

const zh: Words = {
  groups: {
    shops: "店铺",
    ads: "广告",
    social: "社交",
    research: "调研",
    team: "团队",
    private: "私人",
  },
  profiles: {
    support: "客服",
    prices: "价格监控",
    market: "市场调研",
    suppliers: "供应商",
    reviews: "日本评价",
    travel: "旅行",
    banking: "银行",
    forum: "论坛",
    newsletter: "邮件通讯",
    checkout: "支付测试",
  },
  agent: {
    openSeller: "打开卖家页面",
    today: "查看今天的数据",
    openOrders: "打开订单",
    count: "统计新订单：{n}",
    noOrders: "昨天以来没有新订单",
    late: "订单 {id} 已延迟",
    readOrder: "阅读订单 {id}",
    openAccount: "打开账户页面",
    readWarning: "阅读账户警告",
    warning: "账户警告",
    none: "无",
    openPage: "打开页面",
    readPage: "阅读页面",
    sample: "示例回答。在应用中，智能体会在你自己的配置文件里工作。",
    stopped: "已停止",
  },
  messages: {
    task: "回复新消息",
    column: "已回复的消息",
    result: "3 个配置文件中已回复 7 条消息",
    done: "已回复：{names}",
    opens: "打开消息",
    answers: "正在回复 {name}",
    sent: "已回复 {name}",
  },
  sitesSee: "网站看到的信息",
  replay: "重新播放",
  unavailable: "此功能可在应用中使用，演示中不可用。",
  signIn: "已登录",
};

const WORDS = { en, es, fr, ja, ko, pt, ru, vi, zh };
export type DemoLanguage = keyof typeof WORDS;

const known = (asked: string | null): DemoLanguage =>
  asked && asked in WORDS ? (asked as DemoLanguage) : "en";
export const wordsOf = (asked: string | null): Words => WORDS[known(asked)];
/** The frame with the app has its language in its address. */
export const language = known(new URLSearchParams(location.search).get("lang"));
export const words = WORDS[language];
