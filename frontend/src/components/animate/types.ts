import type { Easing } from 'motion/react';

// ----------------------------------------------------------------------

// Tên easing có sẵn hoặc cubic-bezier [x1, y1, x2, y2] (motion >= 12 bắt buộc đủ 4 số).
export type EaseType = Easing;

export type VariantsType = {
  distance?: number;
  durationIn?: number;
  durationOut?: number;
  easeIn?: EaseType;
  easeOut?: EaseType;
};

export type TranHoverType = {
  duration?: number;
  ease?: EaseType;
};

export type TranEnterType = {
  durationIn?: number;
  easeIn?: EaseType;
};

export type TranExitType = {
  durationOut?: number;
  easeOut?: EaseType;
};

export type BackgroundType = {
  colors?: string[];
  duration?: number;
  ease?: EaseType;
};
