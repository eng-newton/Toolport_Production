CREATE TABLE IF NOT EXISTS student_requests (
    id SERIAL PRIMARY KEY,
    tool_id INTEGER NOT NULL REFERENCES tools(id),
    student_id VARCHAR(30) NOT NULL REFERENCES students(student_id),
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    condition_before VARCHAR(30) NOT NULL DEFAULT 'Good',
    status VARCHAR(50) NOT NULL DEFAULT 'Pending',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
