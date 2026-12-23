-- Nhiều Destination cho một Route (tối đa 5, kiểm ở API). Xem design/L1.md, design/plans/route-multi-destination.md.
-- CÓ XOÁ CỘT: chép routes.destination_id sang route_destinations rồi bỏ cột cũ, cùng một transaction.
CREATE TABLE route_destinations (
    route_id       UUID NOT NULL REFERENCES routes (id) ON DELETE CASCADE,
    destination_id UUID NOT NULL REFERENCES destinations (id) ON DELETE RESTRICT,
    -- Thứ tự: Destination đầu tiên là mặc định khi khai báo Incident từ web.
    position       INT  NOT NULL,
    PRIMARY KEY (route_id, destination_id),
    UNIQUE (route_id, position)
);
CREATE INDEX route_destinations_destination ON route_destinations (destination_id);

INSERT INTO route_destinations (route_id, destination_id, position)
    SELECT id, destination_id, 0 FROM routes WHERE destination_id IS NOT NULL;

ALTER TABLE routes DROP COLUMN destination_id;
