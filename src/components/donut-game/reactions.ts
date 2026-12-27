import { type GameEvent, PLAYER_RADIUS } from "@/lib/donut-game";
import { playUiSound } from "@/lib/ui-sounds";
import type { DonutPose, Palette } from "./draw";
import type { Effects } from "./effects";

/** What a reaction may touch. */
export interface Stage {
  fx: Effects;
  palette: Palette;
  pose: DonutPose;
  /** A squash along `axis` that springs back. */
  punch: (amount: number, axis?: number) => void;
  /** Freeze the frame for `seconds`: a hit lands harder. */
  freeze: (seconds: number) => void;
  text: (key: "dodged" | "undercover") => string;
}

/** The look and sound of one game event. */
export function react(event: GameEvent, stage: Stage) {
  const { fx, palette, pose } = stage;
  switch (event.kind) {
    case "collect": {
      const color =
        palette.sprinkles[event.sprinkle % palette.sprinkles.length];
      fx.burst(event.x, event.y, [color], 9, {
        speed: [120, 380],
        size: [7, 11],
        gravity: 500,
      });
      fx.ring(event.x, event.y, color, { from: 6, to: 38, width: 2.5 });
      fx.label(
        event.x,
        event.y - 18,
        `+${event.points}`,
        color,
        14 + Math.min(8, (event.multiplier - 1) * 1.5),
      );
      fx.grid.wave(event.x, event.y, 0.35);
      stage.punch(0.1, Math.atan2(event.y - pose.y, event.x - pose.x));
      playUiSound("tap");
      break;
    }
    case "eat":
      fx.burst(event.x, event.y, [palette.cookie, palette.dark], 18, {
        shape: "crumb",
        speed: [160, 540],
        size: [6, 11],
        gravity: 1100,
      });
      fx.ring(event.x, event.y, palette.cookie, { to: 74, width: 3 });
      fx.label(event.x, event.y - 22, `+${event.points}`, palette.cookie, 20);
      fx.kick(8);
      fx.grid.wave(event.x, event.y, 1);
      stage.freeze(0.07);
      stage.punch(0.22);
      playUiSound("crunch");
      break;
    case "dodge":
      fx.label(
        event.x,
        event.y - 44,
        `${stage.text("dodged")} +${event.points}`,
        palette.ink,
        16,
      );
      fx.ring(event.x, event.y, palette.ink, {
        from: PLAYER_RADIUS,
        to: PLAYER_RADIUS * 3.2,
        life: 0.5,
      });
      playUiSound("toggleOn");
      break;
    case "glasses":
      fx.flashWith(palette.primary, 0.35);
      fx.ring(event.x, event.y, palette.primary, {
        to: 150,
        life: 0.7,
        width: 3,
      });
      fx.burst(event.x, event.y, [palette.primary, palette.ink], 18, {
        shape: "spark",
        speed: [180, 520],
        size: [8, 14],
        gravity: 0,
      });
      fx.label(
        event.x,
        event.y - 34,
        stage.text("undercover"),
        palette.primary,
        18,
      );
      fx.grid.wave(event.x, event.y, 1.2);
      stage.punch(0.26);
      playUiSound("open");
      break;
    case "exposed":
      fx.ring(pose.x, pose.y, palette.ink, {
        from: pose.radius,
        to: pose.radius * 2.6,
      });
      playUiSound("close");
      break;
    case "glassesGone":
      fx.ring(event.x, event.y, palette.primary, {
        from: 26,
        to: 2,
        life: 0.35,
      });
      break;
    case "enter":
      fx.grid.wave(event.x, event.y, 0.45);
      break;
    case "giveUp":
      fx.burst(event.x, event.y, [palette.cookie], 8, {
        shape: "crumb",
        speed: [60, 200],
        size: [5, 8],
        gravity: 600,
      });
      fx.ring(event.x, event.y, palette.cookie, { from: 8, to: 34 });
      break;
    case "scanWarning":
      playUiSound("warning");
      break;
    case "scanSweep":
      fx.kick(3);
      break;
    case "caught":
      fx.flashWith(palette.danger, 1);
      fx.kick(18);
      fx.ring(event.x, event.y, palette.danger, {
        from: PLAYER_RADIUS,
        to: 340,
        life: 1,
        width: 5,
      });
      fx.ring(event.x, event.y, palette.danger, {
        from: PLAYER_RADIUS,
        to: 170,
        life: 0.7,
        width: 3,
      });
      fx.burst(event.x, event.y, palette.sprinkles, 28, {
        speed: [240, 780],
        gravity: 900,
      });
      fx.grid.wave(event.x, event.y, 3);
      playUiSound("error");
      break;
    case "warning":
    case "streakLost":
      break;
  }
}
