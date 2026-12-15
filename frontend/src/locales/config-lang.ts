'use client';

import merge from 'lodash/merge';
// date fns
import { vi as viVNAdapter, enUS as enUSAdapter } from 'date-fns/locale';

// core (MUI)
import { enUS as enUSCore, viVN as viVNCore } from '@mui/material/locale';
// date pickers (MUI)
import { enUS as enUSDate, viVN as viVNDate } from '@mui/x-date-pickers/locales';
// data grid (MUI)
import { enUS as enUSDataGrid, viVN as viVNDataGrid } from '@mui/x-data-grid/locales';

// MUI X 9 chưa dịch paginationDisplayedRows trong viVN (upstream để comment):
// bổ sung để thanh phân trang DataGrid vẫn hiện "1–50 trong 120".
const viVNDataGridPagination = {
  components: {
    MuiDataGrid: {
      defaultProps: {
        localeText: {
          paginationDisplayedRows: ({ from, to, count }: { from: number; to: number; count: number }) =>
            `${from}–${to} trong ${count === -1 ? `hơn ${to}` : count}`,
        },
      },
    },
  },
};

// PLEASE REMOVE `LOCAL STORAGE` WHEN YOU CHANGE SETTINGS.
// ----------------------------------------------------------------------

export const allLangs = [
  {
    label: 'English',
    value: 'en',
    systemValue: merge(enUSDate, enUSDataGrid, enUSCore),
    adapterLocale: enUSAdapter,
    icon: 'flagpack:gb-nir',
    numberFormat: {
      code: 'en-US',
      currency: 'USD',
    },
  },
  {
    label: 'Vietnamese',
    value: 'vi',
    systemValue: merge(viVNDate, viVNDataGrid, viVNDataGridPagination, viVNCore),
    adapterLocale: viVNAdapter,
    icon: 'flagpack:vn',
    numberFormat: {
      code: 'vi-VN',
      currency: 'VND',
    },
  },
];

export const defaultLang = allLangs[1]; // Vietnamese

// GET MORE COUNTRY FLAGS
// https://icon-sets.iconify.design/flagpack/
// https://www.dropbox.com/sh/nec1vwswr9lqbh9/AAB9ufC8iccxvtWi3rzZvndLa?dl=0
