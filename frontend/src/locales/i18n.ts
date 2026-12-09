'use client';

import i18n from 'i18next';
import { initReactI18next } from 'react-i18next';
import LanguageDetector from 'i18next-browser-languagedetector';

import { localStorageGetItem } from 'src/utils/storage-available';

import translationEn from './langs/en.json';
import translationVi from './langs/vi.json';
import { allLangs, defaultLang } from './config-lang';

// ----------------------------------------------------------------------

// Ngôn ngữ đã lưu không còn hỗ trợ (vd fr / cn / ar cũ) → về mặc định tiếng Việt.
const storedLng = localStorageGetItem('i18nextLng', defaultLang.value);
const lng = allLangs.some((l) => l.value === storedLng) ? storedLng : defaultLang.value;

i18n
  .use(LanguageDetector)
  .use(initReactI18next)
  .init({
    resources: {
      en: { translations: translationEn },
      vi: { translations: translationVi },
    },
    lng,
    fallbackLng: 'en',
    debug: false,
    ns: ['translations'],
    defaultNS: 'translations',
    interpolation: {
      escapeValue: false,
    },
  });

export default i18n;
