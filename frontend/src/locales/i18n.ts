'use client';

import i18n from 'i18next';
import { initReactI18next } from 'react-i18next';
import LanguageDetector from 'i18next-browser-languagedetector';

import translationEn from './langs/en.json';
import translationVi from './langs/vi.json';
import { defaultLang } from './config-lang';

// ----------------------------------------------------------------------

// Giao diện không còn nút đổi ngôn ngữ: luôn dùng tiếng Việt, bỏ qua lựa chọn cũ
// trong localStorage để người từng chọn tiếng Anh không bị kẹt.
i18n
  .use(LanguageDetector)
  .use(initReactI18next)
  .init({
    resources: {
      en: { translations: translationEn },
      vi: { translations: translationVi },
    },
    lng: defaultLang.value,
    fallbackLng: 'en',
    debug: false,
    ns: ['translations'],
    defaultNS: 'translations',
    interpolation: {
      escapeValue: false,
    },
  });

export default i18n;
