import type { ComponentProps } from 'react';
import type ReactQuill from 'react-quill-new';

import { Theme, SxProps } from '@mui/material/styles';

// ----------------------------------------------------------------------

export interface EditorProps extends ComponentProps<typeof ReactQuill> {
  error?: boolean;
  simple?: boolean;
  helperText?: React.ReactNode;
  sx?: SxProps<Theme>;
}
