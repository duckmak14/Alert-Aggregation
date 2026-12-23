-- Lọc mức độ trên Destination: nhóm có mức thấp hơn min_severity không có tin gốc trên Destination đó.
-- Xem design/L1.md, design/plans/destination-min-severity.md. Chỉ thêm cột; mặc định 'info' = gửi tất cả như trước.
ALTER TABLE destinations ADD COLUMN min_severity TEXT NOT NULL DEFAULT 'info'
    CHECK (min_severity IN ('info', 'warning', 'critical'));
