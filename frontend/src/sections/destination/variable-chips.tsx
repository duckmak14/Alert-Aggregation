import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';

import { TEMPLATE_VARIABLES } from './email-templates';

type Props = {
  /** Nơi biến được chèn vào, vd. "nội dung". */
  target: string;
  onInsert: (name: string) => void;
};

export function VariableChips({ target, onInsert }: Props) {
  return (
    <div>
      <Typography variant="caption" component="div" sx={{ color: 'text.secondary', mb: 1 }}>
        Bấm để chèn biến vào {target}:
      </Typography>
      <Stack direction="row" useFlexGap sx={{ flexWrap: 'wrap', gap: 0.75 }}>
        {TEMPLATE_VARIABLES.map((v) => (
          <Tooltip key={v.name} title={v.hint ?? `{{${v.name}}}`}>
            <Chip
              size="small"
              variant="outlined"
              label={v.label}
              onClick={() => onInsert(v.name)}
              // Giữ con trỏ và đoạn đang chọn trong ô soạn.
              onMouseDown={(e) => e.preventDefault()}
            />
          </Tooltip>
        ))}
      </Stack>
    </div>
  );
}
