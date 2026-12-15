'use client';

import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';

import { useSettingsContext } from 'src/components/settings';

// Import tại đây (module client) để i18n.init() chạy trong bundle trình duyệt.
// Import side effect từ layout (server component) không đưa module này xuống client.
import './i18n';
import { allLangs, defaultLang } from './config-lang';

// ----------------------------------------------------------------------

export function useLocales() {
  // Đọc từ instance i18next để re-render khi đổi ngôn ngữ (đọc localStorage thì không).
  const { i18n } = useTranslation();

  const currentLang = allLangs.find((lang) => lang.value === i18n.language) || defaultLang;

  return {
    allLangs,
    currentLang,
  };
}

// ----------------------------------------------------------------------

export function useTranslate() {
  const { t, i18n, ready } = useTranslation();

  const settings = useSettingsContext();

  const onChangeLang = useCallback(
    (newlang: string) => {
      i18n.changeLanguage(newlang);
      settings.onChangeDirectionByLang(newlang);
    },
    [i18n, settings]
  );

  return {
    t,
    i18n,
    ready,
    onChangeLang,
  };
}
